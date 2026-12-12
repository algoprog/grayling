//! The gate of whole-sentence correction, a port of the research's `ft/edit_gate.py` and `scripts/common.py: guard` held to the
//! Python by the golden test (tests/correct_golden.rs): the answer is aligned with the sentence word by word, each change gets a kind and
//! a confidence (the summed log-probability of the answer's own tokens in it), and it reaches the threshold of its kind or not (`null`:
//! never). Two rules ([`Rule`]): **per edit** ([`gated`], as published first) shows each change that reaches its threshold, so a sentence can
//! be left half fixed ("I has went … three apples."); **hybrid** ([`gated_hybrid`], `ft/sgate.py` of the research, the rule in use) shows the
//! whole answer when every change reaches the whole-answer thresholds, else the changes that reach the per-edit ones only when no grammar
//! change held back is in a clause with a shown one, else nothing.
//!
//! The names and the arithmetic are the Python's, on purpose: where this reads oddly it is because the thresholds were fitted to that.

use unicode_general_category::{GeneralCategory as Gc, get_general_category};

use super::diff::{levenshtein, opcodes};
use super::vocab::Words;

// ---- what Python's str methods and `re` call a letter ---------------------------------------------------------------------------

fn is_alpha(c: char) -> bool {
    matches!(
        get_general_category(c),
        Gc::UppercaseLetter | Gc::LowercaseLetter | Gc::TitlecaseLetter | Gc::ModifierLetter | Gc::OtherLetter
    )
}

/// `str.isalnum()`.
fn is_alnum(c: char) -> bool {
    is_alpha(c) || matches!(get_general_category(c), Gc::DecimalNumber | Gc::LetterNumber | Gc::OtherNumber)
}

/// `[^\W\d_]`: a letter of a word as `re` has it (`\w` is alnum and `_`, `\d` the decimal digits).
fn is_word_letter(c: char) -> bool {
    is_alnum(c) && c != '_' && get_general_category(c) != Gc::DecimalNumber
}

fn alnum(s: &str) -> String {
    s.chars().filter(|c| is_alnum(*c)).collect()
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

// ---- the guard -------------------------------------------------------------------------------------------------------------------

/// The first word of a letter's Unicode name, for the scripts that matter here (the dominant script of a sentence and of its correction
/// must be the same): Python's `unicodedata.name(ch).split(" ")[0]`.
fn script_of(c: char) -> u32 {
    let u = c as u32;
    match u {
        0x41..=0x5a | 0x61..=0x7a | 0xc0..=0x24f | 0x250..=0x2af | 0x1e00..=0x1eff | 0x2c60..=0x2c7f | 0xa720..=0xa7ff => 1, // LATIN
        0x370..=0x3ff | 0x1f00..=0x1fff => 2,                                                                                // GREEK
        0x400..=0x52f | 0x1c80..=0x1c8f | 0x2de0..=0x2dff | 0xa640..=0xa69f => 3,                                            // CYRILLIC
        0x530..=0x58f => 4,                                                                                                  // ARMENIAN
        0x590..=0x5ff => 5,                                                                                                  // HEBREW
        0x600..=0x6ff | 0x750..=0x77f | 0x8a0..=0x8ff | 0xfb50..=0xfdff | 0xfe70..=0xfeff => 6,                              // ARABIC
        0x3040..=0x309f => 7,                                                                                                // HIRAGANA
        0x30a0..=0x30ff => 8,                                                                                                // KATAKANA
        0x3400..=0x4dbf | 0x4e00..=0x9fff | 0x20000..=0x2a6df => 9,                                                          // CJK
        0x1100..=0x11ff | 0x3130..=0x318f | 0xac00..=0xd7af => 10,                                                           // HANGUL
        0xe00..=0xe7f => 11,                                                                                                 // THAI
        0x10a0..=0x10ff => 12,                                                                                               // GEORGIAN
        _ => 100 + (u >> 7),
    }
}

fn dominant_script(s: &str) -> Option<u32> {
    let mut counts: Vec<(u32, usize)> = Vec::new();
    for c in s.chars().filter(|c| is_alpha(*c)) {
        let sc = script_of(c);
        match counts.iter_mut().find(|(k, _)| *k == sc) {
            Some(e) => e.1 += 1,
            None => counts.push((sc, 1)),
        }
    }
    // (Python's max over a dict keeps the first of equal counts.)
    let mut best: Option<(u32, usize)> = None;
    for (k, n) in counts {
        if best.is_none_or(|b| n > b.1) {
            best = Some((k, n));
        }
    }
    best.map(|b| b.0)
}

fn trigrams(s: &str) -> std::collections::HashMap<[char; 3], i64> {
    let low = lower(s);
    let mut t: Vec<char> = vec![' '];
    let mut in_space = false;
    for c in low.chars() {
        if c.is_whitespace() {
            if !in_space {
                t.push(' ');
            }
            in_space = true;
        } else {
            t.push(c);
            in_space = false;
        }
    }
    t.push(' ');
    let mut m = std::collections::HashMap::new();
    for w in t.windows(3) {
        *m.entry([w[0], w[1], w[2]]).or_insert(0i64) += 1;
    }
    m
}

fn trigram_cos(a: &str, b: &str) -> f64 {
    let (x, y) = (trigrams(a), trigrams(b));
    let num: i64 = x.iter().map(|(k, v)| v * y.get(k).copied().unwrap_or(0)).sum();
    let den = (x.values().map(|v| v * v).sum::<i64>() as f64).sqrt() * (y.values().map(|v| v * v).sum::<i64>() as f64).sqrt();
    if den != 0.0 { num as f64 / den } else { 0.0 }
}

/// `common.guard`: the answer, or the sentence when the answer is empty, much longer or shorter, far from it in characters, in another
/// language (few letter trigrams in common) or another script.
pub fn guard(src: &str, out: &str, max_ratio: f64, max_len: f64, min_len: f64, min_cos: f64) -> bool {
    if out.trim().is_empty() {
        return false;
    }
    let (ls, lo) = (src.chars().count(), out.chars().count());
    if lo as f64 > max_len * ls as f64 + 10.0 || (lo as f64) < min_len * ls as f64 - 10.0 {
        return false;
    }
    let (sc, oc): (Vec<char>, Vec<char>) = (src.chars().collect(), out.chars().collect());
    if levenshtein(&sc, &oc) as f64 / ls.max(1) as f64 > max_ratio {
        return false;
    }
    if ls > 15 && trigram_cos(src, out) < min_cos {
        return false;
    }
    if let (Some(a), Some(b)) = (dominant_script(src), dominant_script(out))
        && a != b
    {
        return false;
    }
    true
}

/// The guard of `fix`: at most half of the characters changed, the length within 1.5 and 0.5 times (plus and minus 10), 0.6 trigram cosine.
pub fn fix_guard(src: &str, out: &str) -> bool {
    guard(src, out, 0.5, 1.5, 0.5, 0.6)
}

// ---- kinds and edits -----------------------------------------------------------------------------------------------------------

/// The word-letter runs of a string (`re.findall(r"[^\W\d_]+", s)`).
fn word_runs(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if is_word_letter(c) {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The kind of a change (`edit_gate.kind_of`, with the kinds grouped as the gate's thresholds are: `EDIT_KINDS=coarse`): `case`, `punct`,
/// `slip_nonword`, `slip_word`, `word_ins`, `word_del`, `other`.
pub fn kind_of(old: &str, new: &str, vocab: &Words) -> &'static str {
    if old.is_empty() {
        return "word_ins";
    }
    if new.is_empty() {
        return "word_del";
    }
    let (ao, an) = (alnum(old), alnum(new));
    if lower(&ao) == lower(&an) {
        if ao != an {
            return "case";
        }
        // The same letters: a space or a mark (the research told them apart, the gate's thresholds do not: all `punct`).
        return "punct";
    }
    if old.split_whitespace().count() == 1 && new.split_whitespace().count() == 1 {
        let d = levenshtein(&lower(&ao).chars().collect::<Vec<_>>(), &lower(&an).chars().collect::<Vec<_>>());
        if d <= 2 {
            let ws = word_runs(&lower(old));
            return if !ws.is_empty() && ws.iter().any(|w| !vocab.contains(w)) { "slip_nonword" } else { "slip_word" };
        }
        if d <= 4 {
            return "other";
        }
    }
    "other"
}

/// A change of the answer against the sentence, by words.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub kind: &'static str,
    /// The summed log-probability of the answer's own tokens in the change; None when there are no tokens.
    pub conf: Option<f64>,
    /// The sentence's words `i1..i2` become `new`.
    pub i1: usize,
    pub i2: usize,
    pub new: Vec<String>,
}

/// The answer's tokens: their text as llama-server gives it, and each one's log-probability (to 4 decimals, as the thresholds were fitted).
#[derive(Debug, Clone, PartialEq)]
pub struct Tok {
    pub text: String,
    pub lp: f64,
}

/// `edit_gate.edits(text, fin, lp)`.
pub fn edits(text: &str, fin: &str, lp: &[Tok], vocab: &Words) -> Vec<Edit> {
    let a: Vec<&str> = text.split_whitespace().collect();
    let b: Vec<&str> = fin.split_whitespace().collect();
    let (mut starts, mut ends) = (Vec::with_capacity(b.len()), Vec::with_capacity(b.len()));
    let mut pos = 0i64;
    for w in &b {
        let n = w.chars().count() as i64;
        starts.push(pos);
        ends.push(pos + n);
        pos += n + 1;
    }
    let mut toks: Vec<(i64, i64, f64)> = Vec::with_capacity(lp.len());
    if !lp.is_empty() {
        let joined: String = lp.iter().map(|t| t.text.as_str()).collect();
        let total = joined.chars().count() as i64;
        let lead = total - joined.trim_start().chars().count() as i64;
        let mut q = -lead;
        for t in lp {
            let n = t.text.chars().count() as i64;
            toks.push((q.max(0), q + n, t.lp));
            q += n;
        }
    }
    let mut out = Vec::new();
    for (i1, i2, j1, j2) in opcodes(&a, &b) {
        let old = a[i1..i2].join(" ");
        let new = b[j1..j2].join(" ");
        let (c1, c2) = if j1 < j2 {
            (starts[j1], ends[j2 - 1])
        } else {
            let c1 = if j1 > 0 { ends[j1 - 1] } else { 0 };
            let c2 = if j1 < b.len() { starts[j1] + 1 } else { c1 + 1 };
            (c1, c2)
        };
        let conf = if toks.is_empty() {
            None
        } else {
            let slack = i64::from(j1 == j2);
            Some(toks.iter().filter(|(s, e, _)| *s < c2 && *e > c1 - slack).map(|t| t.2).sum::<f64>())
        };
        out.push(Edit { kind: kind_of(&old, &new, vocab), conf, i1, i2, new: b[j1..j2].iter().map(|s| s.to_string()).collect() });
    }
    out
}

/// The thresholds of a setting: per kind, the least confidence a change of that kind needs; `None` never.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Thresholds {
    pub case: Option<f64>,
    pub punct: Option<f64>,
    pub slip_nonword: Option<f64>,
    pub slip_word: Option<f64>,
    pub word_ins: Option<f64>,
    pub word_del: Option<f64>,
    pub other: Option<f64>,
}

impl Thresholds {
    pub fn of(&self, kind: &str) -> Option<f64> {
        match kind {
            "case" => self.case,
            "punct" => self.punct,
            "slip_nonword" => self.slip_nonword,
            "slip_word" => self.slip_word,
            "word_ins" => self.word_ins,
            "word_del" => self.word_del,
            _ => self.other,
        }
    }

    /// Whether the gate lets a change through.
    pub fn keeps(&self, e: &Edit) -> bool {
        match (e.conf, self.of(e.kind)) {
            (Some(c), Some(t)) => c >= t,
            _ => false,
        }
    }
}

/// One shown change in characters of the sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
    pub kind: &'static str,
}

/// The changes to show as characters of `text`: each kept `Edit` replaces the span of its words in `text` (the whitespace between the words
/// of a replaced span becomes single spaces, as the Python's re-joined sentence has it); an inserted word goes before the word that follows
/// it (or after the last one), a deleted one leaves with the space after it (before it, at the end).
pub fn shown(text: &str, edits: &[Edit]) -> Vec<Shown> {
    // (start, end) in characters of each word of `text`
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    let n = text.chars().count();
    for (i, c) in text.chars().enumerate() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                spans.push((s, i));
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        spans.push((s, n));
    }
    let mut out = Vec::new();
    for e in edits {
        let joined = e.new.join(" ");
        let (s, en, rep) = if e.i1 < e.i2 && !e.new.is_empty() {
            (spans[e.i1].0, spans[e.i2 - 1].1, joined)
        } else if e.i1 == e.i2 {
            if e.i1 < spans.len() {
                (spans[e.i1].0, spans[e.i1].0, format!("{joined} "))
            } else if let Some(last) = spans.last() {
                (last.1, last.1, format!(" {joined}"))
            } else {
                (0, 0, joined)
            }
        } else if e.i2 < spans.len() {
            (spans[e.i1].0, spans[e.i2].0, String::new())
        } else if e.i1 > 0 {
            (spans[e.i1 - 1].1, spans[e.i2 - 1].1, String::new())
        } else {
            (spans[e.i1].0, spans[e.i2 - 1].1, String::new())
        };
        out.push(Shown { start: s, end: en, replacement: rep, kind: e.kind });
    }
    out
}

/// How a setting's thresholds decide what is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rule {
    /// Each change that reaches its threshold ([`gated`]).
    #[default]
    PerEdit,
    /// The whole answer, or the changes that leave no clause half fixed, or nothing ([`gated_hybrid`]).
    Hybrid,
}

/// `edit_gate.final_edit`'s changes, for `text` and the model's answer: the kept ones as characters of `text`; nothing when the guard
/// refuses the answer or no change reaches its threshold.
pub fn gated(text: &str, answer: &str, lp: &[Tok], t: &Thresholds, vocab: &Words) -> Vec<Shown> {
    if !fix_guard(text, answer) || answer == text {
        return Vec::new();
    }
    let all = edits(text, answer, lp, vocab);
    let kept: Vec<Edit> = all.into_iter().filter(|e| t.keeps(e)).collect();
    shown(text, &kept)
}

/// The kinds of change that can depend on the words around them (an agreement, a tense, a word form): one of them held back next to a
/// shown change can leave the clause half fixed ("people talk" shown, "dont" kept). Case, punctuation and slips into non-words stand alone.
pub fn is_grammar(kind: &str) -> bool {
    matches!(kind, "other" | "word_ins" | "word_del" | "slip_word")
}

/// The clause of each word of `text` (split at white space): a clause ends with a word whose last character, before any closing quotes,
/// is one of `, ; : . ! ? … ) ]` (`ft/sgate.py`'s `CLAUSE_END`).
pub fn clauses(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut c = 0;
    for w in text.split_whitespace() {
        out.push(c);
        let core = w.trim_end_matches(['"', '\'', '”', '’', '»']);
        if core.ends_with([',', ';', ':', '.', '!', '?', '…', ')', ']']) {
            c += 1;
        }
    }
    out
}

/// The research's `V2` with the `clause` rule (`ft/sgate.py`), for `text` and the model's answer, as characters of `text`: every change when
/// each reaches its kind's `whole` threshold; else the changes that reach their per-edit threshold (`edit`), but only when no change of a
/// grammar kind ([`is_grammar`]) that is held back is in the clause of a shown one; else nothing (also when the guard refuses the answer).
pub fn gated_hybrid(text: &str, answer: &str, lp: &[Tok], edit: &Thresholds, whole: &Thresholds, vocab: &Words) -> Vec<Shown> {
    if !fix_guard(text, answer) || answer == text {
        return Vec::new();
    }
    let all = edits(text, answer, lp, vocab);
    if all.is_empty() {
        return Vec::new();
    }
    if all.iter().all(|e| whole.keeps(e)) {
        return shown(text, &all);
    }
    let (kept, held): (Vec<Edit>, Vec<Edit>) = all.into_iter().partition(|e| edit.keeps(e));
    if kept.is_empty() {
        return Vec::new();
    }
    let cl = clauses(text);
    let clause = |e: &Edit| cl.get(e.i1.min(cl.len().saturating_sub(1))).copied().unwrap_or(0);
    let shown_in: std::collections::HashSet<usize> = kept.iter().map(clause).collect();
    if held.iter().any(|e| is_grammar(e.kind) && shown_in.contains(&clause(e))) {
        return Vec::new();
    }
    shown(text, &kept)
}

/// The guard of `improve`: a rewrite may change more than a fix, so only the language is held (the same script and enough letter trigrams
/// in common) and the length (0.5 to 1.6 times, plus and minus 10 characters).
pub fn improve_guard(src: &str, out: &str) -> bool {
    guard(src, out, f64::INFINITY, 1.6, 0.5, 0.35)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One token per word of the answer (with its space before it), with these log-probabilities.
    fn toks(answer: &str, lp: &[f64]) -> Vec<Tok> {
        answer.split(' ').zip(lp).map(|(w, l)| Tok { text: format!(" {w}"), lp: *l }).collect()
    }

    fn t(v: f64) -> Thresholds {
        Thresholds {
            case: Some(v),
            punct: Some(v),
            slip_nonword: Some(v),
            slip_word: Some(v),
            word_ins: Some(v),
            word_del: Some(v),
            other: Some(v),
        }
    }

    fn apply(text: &str, s: &[Shown]) -> String {
        let e: Vec<crate::correct::Edit> = s
            .iter()
            .map(|x| crate::correct::Edit { start: x.start, end: x.end, replacement: x.replacement.clone(), kind: x.kind.into() })
            .collect();
        crate::correct::apply(text, &e)
    }

    #[test]
    fn clauses_end_at_marks_before_closing_quotes() {
        assert_eq!(clauses("Well, I said \"stop.\" and left; then (quietly) slept"), [0, 1, 1, 1, 2, 2, 3, 3, 4]);
        assert_eq!(clauses("one two"), [0, 0]);
        assert!(clauses("").is_empty());
    }

    #[test]
    fn the_hybrid_rule_never_leaves_a_clause_half_fixed() {
        let words = Words::from_words([
            "she", "dont", "like", "when", "people", "talks", "during", "the", "movie", "talk", "doesn't", "and", "it", "said",
        ]);
        let text = "She dont like when people talks during the movie.";
        let answer = "She doesn't like when people talk during the movie.";
        // "dont" -> "doesn't" unsure (-0.66), "talks" -> "talk" sure (-0.07): both changes of one word into another (slip_word)
        let lp = toks(answer, &[-0.01, -0.66, -0.01, -0.01, -0.01, -0.07, -0.01, -0.01, -0.01]);
        let e = edits(text, answer, &lp, &words);
        assert_eq!(e.iter().map(|e| e.kind).collect::<Vec<_>>(), ["slip_word", "slip_word"]);
        // per edit: the half fix
        assert_eq!(apply(text, &gated(text, answer, &lp, &t(-0.1), &words)), "She dont like when people talk during the movie.");
        // hybrid: "dont" is held back in the clause of the shown change, so nothing
        assert!(gated_hybrid(text, answer, &lp, &t(-0.1), &t(-0.1), &words).is_empty());
        // ... unless the whole answer is sure enough
        assert_eq!(apply(text, &gated_hybrid(text, answer, &lp, &t(-0.1), &t(-1.0), &words)), answer);
        // a grammar change held back in another clause does not stop a sure one
        let text = "She dont like it, and people talks.";
        let answer = "She doesn't like it, and people talk.";
        let lp = toks(answer, &[-0.01, -0.66, -0.01, -0.01, -0.01, -0.01, -0.07]);
        assert_eq!(apply(text, &gated_hybrid(text, answer, &lp, &t(-0.1), &t(-0.1), &words)), "She dont like it, and people talk.");
        // a change of case held back in the same clause does not stop it either (it stands alone)
        let text = "she said people talks.";
        let answer = "She said people talk.";
        let lp = toks(answer, &[-0.9, -0.01, -0.01, -0.07]);
        let e = edits(text, answer, &lp, &words);
        assert_eq!(e.iter().map(|e| e.kind).collect::<Vec<_>>(), ["case", "slip_word"]);
        assert_eq!(apply(text, &gated_hybrid(text, answer, &lp, &t(-0.1), &t(-0.1), &words)), "she said people talk.");
        // nothing sure enough: nothing; a refused answer: nothing
        assert!(gated_hybrid(text, answer, &lp, &t(-0.001), &t(-0.001), &words).is_empty());
        assert!(gated_hybrid(text, "Völlig anders, ganz und gar.", &lp, &t(-9.0), &t(-9.0), &words).is_empty());
        assert!(
            is_grammar("other") && is_grammar("slip_word") && !is_grammar("case") && !is_grammar("slip_nonword") && !is_grammar("punct")
        );
    }
}
