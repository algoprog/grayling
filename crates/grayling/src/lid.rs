//! The language guess: naive Bayes over the language model's token ids.
//!
//! lid.json: {"format": "hydor-suggest-lid/1", "languages": [FLORES codes], "top": N, "floor": [one log-probability per language]}.
//! lid.bin: uint32 ids [languages x N] (little-endian) followed by float16 log-probabilities [languages x N]: per language the N
//! tokens it uses most. A token a language does not list scores its floor. The score of a language is the sum over the context's
//! tokens; the prior is uniform; the posterior is the softmax of the scores.

use std::path::Path;

use serde::Deserialize;

use crate::{Error, Result};

const FORMAT: &str = "hydor-suggest-lid/1";
const MIN_TOKENS: usize = 8;
const MIN_POSTERIOR: f64 = 0.9;
const MIN_LETTER_SHARE: f64 = 0.8;

/// The best language of a text, with its posterior and the number of tokens it was guessed on.
#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    /// None when there are too few tokens or the best language's posterior is under 0.9.
    pub lang: Option<String>,
    pub posterior: f64,
    pub tokens: usize,
}

/// The table, sorted by token: the entries of one token are next to each other, and a token's language gains are
/// `logp - floor[language]` in double precision (the stored log-probabilities are float16 values, exact in f32).
pub struct Lid {
    pub languages: Vec<String>,
    floor: Vec<f64>,
    toks: Vec<u32>,
    langs: Vec<u16>,
    logp: Vec<f32>,
}

#[derive(Deserialize)]
struct LidFile {
    format: String,
    languages: Vec<String>,
    top: usize,
    floor: Vec<f64>,
}

impl Lid {
    /// The guess of a release folder: None when it has no language guess (either file is missing).
    pub fn load(folder: &Path) -> Result<Option<Lid>> {
        let (jp, bp) = (folder.join("lid.json"), folder.join("lid.bin"));
        if !(jp.is_file() && bp.is_file()) {
            return Ok(None);
        }
        Lid::from_parts(&std::fs::read_to_string(jp)?, &std::fs::read(bp)?).map(Some)
    }

    /// The table from the two files' contents. Refused when they do not fit each other.
    pub fn from_parts(json: &str, bin: &[u8]) -> Result<Lid> {
        let meta: LidFile = serde_json::from_str(json)?;
        if meta.format != FORMAT {
            return Err(Error::Model(format!("unknown language guess format {:?}", meta.format)));
        }
        let (l, n) = (meta.languages.len(), meta.top);
        let fits = l <= u16::MAX as usize && meta.floor.len() == l && l.checked_mul(n).and_then(|x| x.checked_mul(6)) == Some(bin.len());
        if !fits {
            return Err(Error::Model("lid.bin does not fit lid.json".into()));
        }
        let (ids, lps) = bin.split_at(l * n * 4);
        let mut rows: Vec<(u32, u16, f32)> = Vec::with_capacity(l * n);
        for (k, (id, lp)) in ids.chunks_exact(4).zip(lps.chunks_exact(2)).enumerate() {
            let tok = u32::from_le_bytes([id[0], id[1], id[2], id[3]]);
            let v = half::f16::from_le_bytes([lp[0], lp[1]]).to_f32();
            rows.push((tok, (k / n) as u16, v));
        }
        rows.sort_unstable_by_key(|r| r.0);
        let (toks, langs, logp) =
            (rows.iter().map(|r| r.0).collect(), rows.iter().map(|r| r.1).collect(), rows.iter().map(|r| r.2).collect());
        Ok(Lid { languages: meta.languages, floor: meta.floor, toks, langs, logp })
    }

    /// The score of each language for a context of token ids: the floor for each token, plus the gain of each token the language lists.
    pub fn scores(&self, ids: &[u32]) -> Vec<f64> {
        let mut s: Vec<f64> = self.floor.iter().map(|f| f * ids.len() as f64).collect();
        let mut sorted = ids.to_vec();
        sorted.sort_unstable();
        let mut i = 0;
        while i < sorted.len() {
            let tok = sorted[i];
            let mut j = i;
            while j < sorted.len() && sorted[j] == tok {
                j += 1;
            }
            let count = (j - i) as f64;
            let start = self.toks.partition_point(|&t| t < tok);
            for k in start..self.toks.len() {
                if self.toks[k] != tok {
                    break;
                }
                let lang = self.langs[k] as usize;
                s[lang] += count * (self.logp[k] as f64 - self.floor[lang]);
            }
            i = j;
        }
        s
    }

    /// The likeliest language of some token ids, sure or not (None for no tokens).
    pub fn best(&self, ids: &[u32]) -> Option<&str> {
        if ids.is_empty() || self.languages.is_empty() {
            return None;
        }
        let s = self.scores(ids);
        let mut best = 0;
        for (i, &x) in s.iter().enumerate() {
            if x > s[best] {
                best = i;
            }
        }
        Some(&self.languages[best])
    }

    /// The language of a context of token ids: None when there are fewer than 8 tokens or the best language's posterior is under 0.9.
    pub fn guess(&self, ids: &[u32]) -> Guess {
        self.guess_with(ids, MIN_TOKENS, MIN_POSTERIOR)
    }

    fn guess_with(&self, ids: &[u32], min_tokens: usize, min_posterior: f64) -> Guess {
        let n = ids.len();
        if n < min_tokens || self.languages.is_empty() {
            return Guess { lang: None, posterior: 0.0, tokens: n };
        }
        let s = self.scores(ids);
        let top = s.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let e: Vec<f64> = s.iter().map(|x| (x - top).exp()).collect();
        let total: f64 = e.iter().sum();
        // the first of equal values wins, as NumPy's argmax
        let mut best = 0;
        for (i, &x) in e.iter().enumerate() {
            if x > e[best] {
                best = i;
            }
        }
        let posterior = e[best] / total;
        let lang = (posterior >= min_posterior).then(|| self.languages[best].clone());
        Guess { lang, posterior, tokens: n }
    }
}

/// Whether letters are at least 80% of the non-space characters of the text: a language is only guessed on text, not on code, paths
/// or URLs (which were guessed as some language with a posterior over 0.9). Letters are Unicode categories L* and M*: the vowel signs
/// of Indic scripts are marks, and Hindi or Bengali text would fall to 64-69% with L* alone.
pub fn mostly_letters(text: &str) -> bool {
    let (mut n, mut k) = (0usize, 0usize);
    for ch in text.chars() {
        if py_isspace(ch) {
            continue;
        }
        n += 1;
        let c = unicode_general_category::get_general_category(ch);
        if is_letter_or_mark(c) {
            k += 1;
        }
    }
    n > 0 && k as f64 >= MIN_LETTER_SHARE * n as f64
}

fn is_letter_or_mark(c: unicode_general_category::GeneralCategory) -> bool {
    use unicode_general_category::GeneralCategory::*;
    matches!(
        c,
        UppercaseLetter | LowercaseLetter | TitlecaseLetter | ModifierLetter | OtherLetter | NonspacingMark | SpacingMark | EnclosingMark
    )
}

/// Python's str.isspace() of one character (the crate's text module has the same rule for the rest of the engine).
fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table of two languages over tokens 1..=40 (the rest of the ids take the floor).
    fn table() -> Lid {
        let floor = [-8.0f64, -7.5];
        let json = format!(r#"{{"format":"{FORMAT}","languages":["a","b"],"top":3,"floor":[{},{}]}}"#, floor[0], floor[1]);
        // language a: tokens 1, 2, 3; language b: tokens 2, 3, 4 (float16 values)
        let ids: [u32; 6] = [1, 2, 3, 2, 3, 4];
        let lps: [f32; 6] = [-1.0, -2.0, -3.0, -1.5, -2.5, -0.5];
        let mut bin = Vec::new();
        for i in ids {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        for v in lps {
            bin.extend_from_slice(&half::f16::from_f32(v).to_le_bytes());
        }
        Lid::from_parts(&json, &bin).unwrap()
    }

    #[test]
    fn scores_are_the_floor_plus_the_gains() {
        let t = table();
        let s = t.scores(&[1, 2, 2, 9]);
        // a: floor*4 + (logp(1) - floor) + 2*(logp(2) - floor)
        let a = -8.0 * 4.0 + (-1.0 + 8.0) + 2.0 * (-2.0 + 8.0);
        // b: floor*4 + 2*(logp_b(2) - floor_b)
        let b = -7.5 * 4.0 + 2.0 * (-1.5 + 7.5);
        assert!((s[0] - a).abs() < 1e-9);
        assert!((s[1] - b).abs() < 1e-9);
        assert_eq!(t.scores(&[]), vec![0.0, 0.0]);
    }

    #[test]
    fn too_few_tokens_is_no_language() {
        let t = table();
        let g = t.guess(&[1, 2, 3]);
        assert_eq!(g.lang, None);
        assert_eq!(g.tokens, 3);
    }

    #[test]
    fn unsure_is_no_language() {
        let t = table();
        let ids = [1u32, 2, 3, 2, 3, 1, 2, 1];
        assert_eq!(t.guess_with(&ids, 8, 1.1).lang, None);
        assert_eq!(t.guess_with(&ids, 8, 0.0).lang.as_deref(), Some("a"));
    }

    #[test]
    fn mostly_letters_only_guesses_on_text() {
        assert!(mostly_letters("the quick brown fox, jumps over 2 dogs."));
        assert!(mostly_letters("मुझे आपकी मदद के लिए बहुत धन्यवाद, कृपया यह फ़ाइल भेजें"));
        assert!(mostly_letters("ευχαριστώ πολύ"));
        assert!(!mostly_letters("def foo(x): return x[0] + 1  # /usr/bin/env"));
        assert!(!mostly_letters("https://example.com/a/b?c=1&d=2"));
        assert!(!mostly_letters("   "));
        assert!(!mostly_letters(""));
    }

    #[test]
    fn files_that_do_not_fit_are_refused() {
        let json = format!(r#"{{"format":"{FORMAT}","languages":["a"],"top":2,"floor":[-1.0]}}"#);
        assert!(Lid::from_parts(&json, &[0u8; 11]).is_err());
        assert!(Lid::from_parts(&json, &[0u8; 12]).is_ok());
        let other = json.replace(FORMAT, "other/1");
        assert!(Lid::from_parts(&other, &[0u8; 12]).is_err());
    }

    #[test]
    fn no_files_no_guess() {
        let d = std::env::temp_dir().join(format!("grayling-lid-none-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(Lid::load(&d).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
