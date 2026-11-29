//! The small model's ids, the contexts it and the language model read, and the cut of a typed text.
//!
//! The small model's ids are six specials, then every Qwen3.5 id shifted by six (a "full" vocabulary: nothing is out of
//! vocabulary). Both models read the same Qwen3.5 token ids; only the small model's input is shifted and framed by the specials.

use std::sync::Arc;

use crate::api::Surface;
use crate::rows::Row;
use crate::text::{is_space, rstrip};

pub const SPECIALS: [&str; 6] = ["<unk>", "<bos>", "<eos>", "<agent>", "<user>", "<doc>"];
pub const UNK: u32 = 0;
pub const BOS: u32 = 1;
pub const EOS: u32 = 2;
pub const AGENT: u32 = 3;
pub const USER: u32 = 4;
pub const DOC: u32 = 5;
pub const NSPEC: u32 = 6;
/// The specials the model never predicts as a next token (only `<unk>` and `<eos>` are outputs).
pub const NEVER_PREDICT: [u32; 4] = [BOS, AGENT, USER, DOC];
/// The cap on the tokens of one context part (100 words are about 130 tokens in English).
pub const MAX_CTX_TOKENS: usize = 256;
const START_FALLBACK: &str = "\n\n";

/// Qwen ids -> the small model's ids.
pub fn to_slm(ids: &[u32]) -> Vec<u32> {
    ids.iter().map(|&i| i + NSPEC).collect()
}

/// The last `n` of a list; as Python's `x[-n:]`, 0 gives all of it.
fn last_n(ids: &[u32], n: usize) -> &[u32] {
    if n == 0 || n >= ids.len() { ids } else { &ids[ids.len() - n..] }
}

/// The small model's ids before the target (all given in the small model's ids).
///
/// Chat: `<bos> <agent> a... <user> u... <user>`; anything else: `<bos> <doc> d... <doc>`; empty parts are left out. The closing
/// marker is always there, so with no context a chat prefix is `<bos> <user>` and a text prefix `<bos> <doc>`. Each part keeps its
/// last `max_ctx` tokens.
pub fn prefix_from_ids(surface: Surface, agent: &[u32], user: &[u32], doc: &[u32], max_ctx: usize) -> Vec<u32> {
    let mut ids = vec![BOS];
    if surface == Surface::Chat {
        if !agent.is_empty() {
            ids.push(AGENT);
            ids.extend_from_slice(last_n(agent, max_ctx));
        }
        if !user.is_empty() {
            ids.push(USER);
            ids.extend_from_slice(last_n(user, max_ctx));
        }
        ids.push(USER);
    } else {
        ids.push(DOC);
        if !doc.is_empty() {
            ids.extend_from_slice(last_n(doc, max_ctx));
            ids.push(DOC);
        }
    }
    ids
}

/// The text the language model reads before the target: the non-empty context parts, each followed by a blank line (only the blank
/// line when there is no context).
pub fn build_prefix(agent: &str, user: &str, doc: &str) -> String {
    let mut out = String::new();
    for p in [agent, user, doc] {
        if !p.is_empty() {
            out.push_str(p);
            out.push_str("\n\n");
        }
    }
    if out.is_empty() { START_FALLBACK.to_string() } else { out }
}

/// Start offsets (in bytes) of the words of a text: maximal runs of non-whitespace.
fn word_starts(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut prev = true;
    for (i, ch) in text.char_indices() {
        let ws = is_space(ch);
        if prev && !ws {
            out.push(i);
        }
        prev = ws;
    }
    out
}

/// The text from the n-th word from the end to the end of the last word ("" if n <= 0 or there is none).
pub fn last_words(text: &str, n: i64) -> &str {
    if n <= 0 {
        return "";
    }
    let starts = word_starts(text);
    if starts.is_empty() {
        return "";
    }
    let n = usize::try_from(n).unwrap_or(usize::MAX);
    let from = starts[starts.len().saturating_sub(n)];
    &text[from..rstrip(text).len()]
}

/// `(context, R)`: R is the word being typed with the whitespace before it (at a word boundary right after whitespace, that
/// whitespace), context is everything before it.
pub fn split_typed(text: &str) -> (&str, &str) {
    let mut i = text.len();
    for (at, c) in text.char_indices().rev() {
        if is_space(c) {
            break;
        }
        i = at;
    }
    let mut j = i;
    for (at, c) in text[..i].char_indices().rev() {
        if !is_space(c) {
            break;
        }
        j = at;
    }
    text.split_at(j)
}

/// The small model's log-softmax row (the specials it never predicts are at -inf) -> (the chances over the language model's ids,
/// the chance of `<unk>`). Its `<eos>` chance goes to the language model's end-of-text id (the decoder's "the word ends" check reads it).
pub fn spread(logp: &[f32], eos: Option<u32>) -> (Row, f64) {
    let at = |i: u32| logp.get(i as usize).map_or(0.0, |v| v.exp());
    let unk = at(UNK) as f64;
    // the exponentials of a row of 248,320 entries are made by the vector kernel, straight into the shared slice
    let mut out = crate::simd::exp_shared(logp.get(NSPEC as usize..).unwrap_or(&[]));
    if let Some(e) = eos
        && let Some(slot) = Arc::get_mut(&mut out).and_then(|o| o.get_mut(e as usize))
    {
        *slot = at(EOS);
    }
    (out, unk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts() {
        assert_eq!(split_typed(""), ("", ""));
        assert_eq!(split_typed("hello wor"), ("hello", " wor"));
        assert_eq!(split_typed("hello  "), ("hello", "  "));
        assert_eq!(split_typed("  hi"), ("", "  hi"));
        assert_eq!(last_words("a bb ccc  ", 2), "bb ccc");
        assert_eq!(last_words("a bb", 5), "a bb");
        assert_eq!(last_words("  ", 1), "");
        assert_eq!(last_words("a", 0), "");
    }

    #[test]
    fn prefixes() {
        assert_eq!(prefix_from_ids(Surface::Chat, &[], &[], &[], 256), [BOS, USER]);
        assert_eq!(prefix_from_ids(Surface::Text, &[], &[], &[], 256), [BOS, DOC]);
        assert_eq!(prefix_from_ids(Surface::Chat, &[7, 8, 9], &[10], &[], 2), [BOS, AGENT, 8, 9, USER, 10, USER]);
        assert_eq!(prefix_from_ids(Surface::Doc, &[], &[], &[1, 2, 3], 2), [BOS, DOC, 2, 3, DOC]);
        assert_eq!(build_prefix("", "", ""), "\n\n");
        assert_eq!(build_prefix("a", "", "d"), "a\n\nd\n\n");
        assert_eq!(to_slm(&[0, 5]), [6, 11]);
    }

    #[test]
    fn spreading_moves_eos() {
        let lp = [
            0.5f32.ln(),
            f32::NEG_INFINITY,
            0.25f32.ln(),
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
            0.125f32.ln(),
            0.125f32.ln(),
        ];
        let (p, unk) = spread(&lp, Some(1));
        assert!((unk - 0.5).abs() < 1e-7);
        assert_eq!(p.len(), 2);
        assert!((p[0] - 0.125).abs() < 1e-7 && (p[1] - 0.25).abs() < 1e-7);
        assert!((spread(&lp, None).0[1] - 0.125).abs() < 1e-7);
    }
}
