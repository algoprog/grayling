//! `GRAYLING_FAKE=1`: a brain for end-to-end tests of whatever talks to the host (a client, an app, a text box in a page), with
//! no models, no download and no set-up: the status is `ready` at once, and answers come from a short list of words, so that they are
//! the same on every computer and every run.
//!
//! What it does (docs/host.md, "The fake brain"):
//!
//! - **Completes** the word being typed: the longest word of the list that begins with the letters typed (at least 3 of them; ties go to
//!   the one that sorts first). The list is about 60 common English words, and a few Spanish, French, German and Greek ones.
//! - **Says the next word** after some words (`thank` → ` you`, `looking` → ` forward`, `good` → ` morning`…): as `next` when the word
//!   is being completed (or is whole), as the word itself when the text ends with a space after it.
//! - **Fixes** a dozen misspellings (`definately`, `recieve`, `teh`, `seperate`, `occured`, `untill`, `tommorow`, `wich`, `adress`,
//!   `goverment`, `beleive`, `accomodate`) when `fix` is asked for: the word at the caret, or the one just before it.
//!
//! - **Corrects whole sentences** (`correct`): the same misspellings fixed in the sentence, a lone `i` made `I`, the first letter made a
//!   capital; `improve` also rewrites a few phrases (`very good` → `great`, `a lot of` → `many`, `really big` → `huge`,
//!   `kind of` → `somewhat`). The edits are the protocol's, offsets in characters of the sentence asked about.
//!
//! Everything else is the real host: the stores, the protocol, the queue, the settings and the status. Learning is refused (there is
//! nothing to learn into), and no language model is started (its status says so).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use grayling_protocol::messages::*;

use crate::seams::*;
use crate::worker::{Brain, BrainError, BrainLoaded, LoadSpec};

/// Words to complete with: the word and the language it is from (FLORES code).
const WORDS: &[(&str, &str)] = &[
    ("about", "eng_Latn"),
    ("absolutely", "eng_Latn"),
    ("again", "eng_Latn"),
    ("because", "eng_Latn"),
    ("before", "eng_Latn"),
    ("between", "eng_Latn"),
    ("certainly", "eng_Latn"),
    ("changes", "eng_Latn"),
    ("could", "eng_Latn"),
    ("different", "eng_Latn"),
    ("document", "eng_Latn"),
    ("everything", "eng_Latn"),
    ("example", "eng_Latn"),
    ("following", "eng_Latn"),
    ("friend", "eng_Latn"),
    ("good", "eng_Latn"),
    ("great", "eng_Latn"),
    ("hello", "eng_Latn"),
    ("however", "eng_Latn"),
    ("important", "eng_Latn"),
    ("information", "eng_Latn"),
    ("looking", "eng_Latn"),
    ("meeting", "eng_Latn"),
    ("message", "eng_Latn"),
    ("morning", "eng_Latn"),
    ("necessary", "eng_Latn"),
    ("nothing", "eng_Latn"),
    ("people", "eng_Latn"),
    ("please", "eng_Latn"),
    ("possible", "eng_Latn"),
    ("probably", "eng_Latn"),
    ("problem", "eng_Latn"),
    ("question", "eng_Latn"),
    ("really", "eng_Latn"),
    ("receive", "eng_Latn"),
    ("regards", "eng_Latn"),
    ("remember", "eng_Latn"),
    ("separate", "eng_Latn"),
    ("should", "eng_Latn"),
    ("something", "eng_Latn"),
    ("sorry", "eng_Latn"),
    ("sometimes", "eng_Latn"),
    ("still", "eng_Latn"),
    ("suggestion", "eng_Latn"),
    ("thanks", "eng_Latn"),
    ("thank", "eng_Latn"),
    ("their", "eng_Latn"),
    ("there", "eng_Latn"),
    ("think", "eng_Latn"),
    ("through", "eng_Latn"),
    ("tomorrow", "eng_Latn"),
    ("understand", "eng_Latn"),
    ("until", "eng_Latn"),
    ("very", "eng_Latn"),
    ("weekend", "eng_Latn"),
    ("which", "eng_Latn"),
    ("without", "eng_Latn"),
    ("wonderful", "eng_Latn"),
    ("would", "eng_Latn"),
    ("yesterday", "eng_Latn"),
    ("gracias", "spa_Latn"),
    ("buenos", "spa_Latn"),
    ("mañana", "spa_Latn"),
    ("bonjour", "fra_Latn"),
    ("merci", "fra_Latn"),
    ("beaucoup", "fra_Latn"),
    ("danke", "deu_Latn"),
    ("bitte", "deu_Latn"),
    ("freundlichen", "deu_Latn"),
    ("καλημέρα", "ell_Grek"),
    ("ευχαριστώ", "ell_Grek"),
];

/// The word that follows a word, for some words.
const NEXT: &[(&str, &str)] = &[
    ("thank", "you"),
    ("thanks", "for"),
    ("looking", "forward"),
    ("best", "regards"),
    ("good", "morning"),
    ("please", "let"),
    ("hello", "there"),
    ("sorry", "about"),
    ("weekend", "plans"),
    ("see", "you"),
    ("how", "are"),
    ("gracias", "por"),
    ("buenos", "días"),
    ("merci", "beaucoup"),
    ("danke", "schön"),
    ("καλημέρα", "σας"),
];

/// Misspellings and their fixes.
const FIXES: &[(&str, &str)] = &[
    ("definately", "definitely"),
    ("recieve", "receive"),
    ("teh", "the"),
    ("seperate", "separate"),
    ("occured", "occurred"),
    ("untill", "until"),
    ("tommorow", "tomorrow"),
    ("wich", "which"),
    ("adress", "address"),
    ("goverment", "government"),
    ("beleive", "believe"),
    ("accomodate", "accommodate"),
];

fn is_letter(c: char) -> bool {
    c.is_alphabetic() || c == '\''
}

/// The letters at the end of `s` (the word being typed), and what precedes them.
fn split_tail(s: &str) -> (&str, &str) {
    let start = s.char_indices().rev().take_while(|(_, c)| is_letter(*c)).last().map_or(s.len(), |(i, _)| i);
    (&s[..start], &s[start..])
}

/// The word that ends `s` once the spaces at its end are taken off, and how many UTF-16 units from its start to the end of `s`.
fn last_word(s: &str) -> Option<(String, usize)> {
    let trimmed = s.trim_end_matches(char::is_whitespace);
    let (_, w) = split_tail(trimmed);
    if w.is_empty() {
        return None;
    }
    Some((w.to_string(), s[trimmed.len() - w.len()..].encode_utf16().count()))
}

/// The longest word of the list that begins with `prefix` (at least 3 letters, compared without case); the first in the list's order of
/// the same length.
fn complete(prefix: &str) -> Option<(&'static str, &'static str)> {
    if prefix.chars().count() < 3 {
        return None;
    }
    let low = prefix.to_lowercase();
    let mut best: Option<(&str, &str)> = None;
    for (w, lang) in WORDS {
        if w.starts_with(&low) && w.chars().count() > best.map_or(0, |b| b.0.chars().count()) {
            best = Some((w, lang));
        }
    }
    best
}

fn next_of(word: &str) -> Option<&'static str> {
    let low = word.to_lowercase();
    NEXT.iter().find(|(w, _)| *w == low).map(|(_, n)| *n)
}

fn fix_of(word: &str) -> Option<String> {
    let low = word.to_lowercase();
    let (_, right) = FIXES.iter().find(|(w, _)| *w == low)?;
    // A capital letter at the start stays.
    let mut cs = word.chars();
    Some(match cs.next() {
        Some(c) if c.is_uppercase() => {
            let mut s: String = right.chars().next().into_iter().flat_map(char::to_uppercase).collect();
            s.extend(right.chars().skip(1));
            s
        }
        _ => right.to_string(),
    })
}

/// The answer to a request, from the list.
pub fn answer_for(req: &SuggestRequest) -> Answer {
    let theta = 0.2;
    let mut a = Answer {
        word: String::new(),
        next: String::new(),
        conf: 0.0,
        conf_next: 0.0,
        theta,
        show: false,
        show_next: false,
        plan: Plan::Slm,
        lang: None,
        model: Some("base".into()),
        fix: None,
        rows: 1,
        ms: Millis { total: 0.1, llm: 0.0, slm: 0.1 },
        extra: Default::default(),
    };
    let (before, tail) = split_tail(&req.text);
    // Letters right after the caret are the rest of the word being typed (the real engine looks inside the text too; the fake leaves
    // a word with its end after the caret alone, unless it is told they are another word).
    let inside = !req.apart && req.after.as_deref().and_then(|s| s.chars().next()).is_some_and(is_letter);
    if req.want != Want::Fix && !inside {
        if let Some((w, lang)) = complete(tail) {
            let rest: String = w.chars().skip(tail.chars().count()).collect();
            a.lang = Some(lang.into());
            if !rest.is_empty() {
                a.word = rest;
                a.conf = 0.9;
                a.show = true;
            }
            if let Some(n) = next_of(w) {
                a.next = format!(" {n}");
                a.conf_next = 0.8;
                a.show_next = true;
                // (The word is whole: what shows is the next one.)
                a.show = true;
                a.conf = a.conf.max(0.9);
            }
        } else if tail.is_empty() && before.ends_with(char::is_whitespace) {
            // A word was just ended with a space: the next one is what shows, when this one has a next.
            if let Some((w, _)) = last_word(before)
                && let Some(n) = next_of(&w)
            {
                a.word = n.to_string();
                a.conf = 0.8;
                a.show = true;
                a.lang = Some("eng_Latn".into());
            }
        }
    }
    if req.fix {
        // The word at the caret, else the one just before it.
        let candidate = if !tail.is_empty() { Some((tail.to_string(), tail.encode_utf16().count())) } else { last_word(&req.text) };
        if let Some((w, back)) = candidate
            && let Some(right) = fix_of(&w)
        {
            a.fix = Some(FixAnswer { back, typed: w, word: right, conf: 0.95, open: false });
        }
    }
    a
}

/// Phrases `improve` rewrites (matched without case, whole words).
const PHRASES: &[(&str, &str)] = &[("very good", "great"), ("a lot of", "many"), ("really big", "huge"), ("kind of", "somewhat")];

fn upper_first(s: &str) -> String {
    let mut cs = s.chars();
    cs.next().into_iter().flat_map(char::to_uppercase).chain(cs).collect()
}

/// The correction of a sentence, from the lists (docs/host.md, "The fake brain"): the edits in order, offsets in characters of `req.text`.
pub fn correct_for(req: &CorrectRequest) -> Correction {
    let chars: Vec<char> = req.text.chars().collect();
    let mut words: Vec<(usize, usize)> = Vec::new(); // (start, end) in chars
    let mut i = 0;
    while i < chars.len() {
        if is_letter(chars[i]) {
            let s = i;
            while i < chars.len() && is_letter(chars[i]) {
                i += 1;
            }
            words.push((s, i));
        } else {
            i += 1;
        }
    }
    let mut edits: Vec<CorrectEdit> = Vec::new();
    for (n, &(s, e)) in words.iter().enumerate() {
        let w: String = chars[s..e].iter().collect();
        let mut right = fix_of(&w);
        let mut kind = "slip_nonword";
        if right.is_none() && w == "i" {
            right = Some("I".into());
            kind = "case";
        }
        if n == 0 && w.chars().next().is_some_and(char::is_lowercase) {
            right = Some(upper_first(right.as_deref().unwrap_or(&w)));
            if kind == "slip_nonword" && fix_of(&w).is_none() {
                kind = "case";
            }
        }
        if let Some(r) = right.filter(|r| *r != w) {
            edits.push(CorrectEdit { start: s, end: e, replacement: r, kind: kind.into() });
        }
    }
    if req.mode == CorrectMode::Improve {
        let low: Vec<char> = req.text.to_lowercase().chars().collect();
        // (lower-casing keeps the number of characters for the letters of the lists; a sentence where it does not gets none of these)
        if low.len() == chars.len() {
            for (from, to) in PHRASES {
                let pat: Vec<char> = from.chars().collect();
                let mut at = 0;
                while at + pat.len() <= low.len() {
                    if low[at..at + pat.len()] == pat[..]
                        && (at == 0 || !is_letter(low[at - 1]))
                        && low.get(at + pat.len()).is_none_or(|c| !is_letter(*c))
                        && !edits.iter().any(|e| e.start < at + pat.len() && at < e.end)
                    {
                        edits.push(CorrectEdit { start: at, end: at + pat.len(), replacement: (*to).into(), kind: "other".into() });
                        at += pat.len();
                    } else {
                        at += 1;
                    }
                }
            }
        }
        edits.sort_by_key(|e| e.start);
    }
    Correction { text: apply_edits(&req.text, &edits), edits, ms: Millis { total: 0.1, llm: 0.1, slm: 0.0 } }
}

/// The fake brain: loads at once, answers from the list.
pub struct ListBrain;

impl Brain for ListBrain {
    fn load(&mut self, _: &LoadSpec) -> Result<BrainLoaded, String> {
        Ok(BrainLoaded { model: "base".into(), languages: BTreeMap::new(), personal_error: None })
    }
    fn set_llm(&mut self, _: Option<&str>) {}
    fn suggest(&mut self, req: &SuggestRequest, _cancel: &AtomicBool) -> Result<Answer, BrainError> {
        Ok(answer_for(req))
    }
    fn correct(&mut self, req: &CorrectRequest, _cancel: &AtomicBool) -> Result<Correction, BrainError> {
        Ok(correct_for(req))
    }
    fn session(&mut self, _: &str, _: &[String], _: Option<&[bool]>) {}
    fn unload(&mut self) {}
}

/// The language model of the fake, when `GRAYLING_LLAMA_SERVER` and `GRAYLING_GGUF` name files: the host then starts that program as it
/// starts llama-server (a copy of this program named `llama-server` is one: [`llama_standin`]), so that a test can count the processes
/// the host keeps. The brain does not use it.
fn llm_standin() -> Option<LlmFiles> {
    let file = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_file());
    Some(LlmFiles { binary: file("GRAYLING_LLAMA_SERVER")?, gguf: file("GRAYLING_GGUF")? })
}

/// Whether this program was started as `llama-server` (a copy of it under that name).
pub fn is_llama_standin() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().eq_ignore_ascii_case("llama-server")))
        .unwrap_or(false)
}

/// llama-server as the fake host's tests have it: answers `GET /health` with `{"status": "ok"}` on the port it is given (`--port`), and
/// goes on until it is killed.
pub fn llama_standin(args: Vec<String>) -> std::process::ExitCode {
    use std::io::{Read, Write};
    let port = args.iter().position(|a| a == "--port").and_then(|i| args.get(i + 1)).and_then(|p| p.parse::<u16>().ok());
    let Some(port) = port else {
        eprintln!("llama-server (the stand-in): --port is needed");
        return std::process::ExitCode::from(2);
    };
    let listener = match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("llama-server (the stand-in): {e}");
            return std::process::ExitCode::from(1);
        }
    };
    for stream in listener.incoming() {
        let Ok(mut s) = stream else { continue };
        let mut buf = [0u8; 1024];
        let _ = s.read(&mut buf);
        let body = r#"{"status":"ok"}"#;
        let _ = write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }
    std::process::ExitCode::SUCCESS
}

/// A set-up that is ready at once: nothing to download, no language model (but a stand-in's: [`llm_standin`]).
pub struct ReadySetup {
    dir: PathBuf,
}

impl ReadySetup {
    pub fn new(dir: PathBuf) -> ReadySetup {
        ReadySetup { dir }
    }
}

impl Setup for ReadySetup {
    fn ready(&self) -> Result<SetupPaths, Why> {
        let mut p = SetupPaths::new(self.dir.clone());
        p.base = "fake".into();
        Ok(p)
    }
    fn llm_files(&self, _: Quant) -> Option<LlmFiles> {
        llm_standin()
    }
    fn prepare(&self, _: Prepare, _: Progress) -> BoxFuture<Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn correct_note(&self) -> Option<LlmStatus> {
        Some(LlmStatus::of(LlmState::Ready))
    }
    fn llm_absent(&self) -> Option<String> {
        llm_standin().is_none().then(|| "There is no language model with GRAYLING_FAKE".into())
    }
}

/// Learning is refused: there is no model to learn into.
pub struct PretendLearn;

impl Learn for PretendLearn {
    fn training(&self) -> TrainingStatus {
        TrainingStatus::idle()
    }
    fn active(&self) -> bool {
        false
    }
    fn learn(&self, _action: LearnAction) -> Result<(), String> {
        Err("learning is not available with GRAYLING_FAKE".into())
    }
    fn provide(&self, _: u64, _: &Who, _: Provide) {}
    fn texts(&self, _: u64, _: TextsReply) {}
    fn disconnected(&self, _: u64) {}
}

/// The brain of the fake, for `Parts`.
pub fn brain() -> BrainFactory {
    Box::new(|| Box::new(ListBrain))
}

/// Whether `GRAYLING_FAKE` asks for the fake (any value but empty, `0`, `off` and `false`).
pub fn wanted() -> bool {
    std::env::var("GRAYLING_FAKE").is_ok_and(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "0" | "off" | "false" | "no"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(text: &str) -> SuggestRequest {
        SuggestRequest { text: text.into(), ..Default::default() }
    }

    #[test]
    fn completes_by_the_longest_word_of_three_letters_or_more() {
        let a = answer_for(&r("Could you tell me about the perio"));
        assert!(!a.show, "no word of the list begins with 'perio'");
        let a = answer_for(&r("I will call you tom"));
        assert_eq!((a.word.as_str(), a.show), ("orrow", true));
        let a = answer_for(&r("see the th"));
        assert!(!a.show, "two letters are not enough");
        // 'thank' and 'thanks' both begin with 'tha': the longer one.
        let a = answer_for(&r("tha"));
        assert_eq!(a.word, "nks");
        assert_eq!(a.next, " for");
        let a = answer_for(&r("Bonj"));
        assert_eq!((a.word.as_str(), a.lang.as_deref()), ("our", Some("fra_Latn")));
        let a = answer_for(&r("Ευχαρ"));
        assert_eq!(a.word, "ιστώ");
    }

    #[test]
    fn says_a_next_word() {
        let a = answer_for(&r("Looking"));
        assert_eq!(a.word, "");
        assert_eq!((a.next.as_str(), a.show_next), (" forward", true));
        let a = answer_for(&r("good "));
        assert_eq!((a.word.as_str(), a.show), ("morning", true));
    }

    #[test]
    fn fixes_a_word_typed_wrong() {
        let mut q = r("I will definately");
        q.fix = true;
        let f = answer_for(&q).fix.unwrap();
        assert_eq!((f.typed.as_str(), f.word.as_str(), f.back), ("definately", "definitely", 10));
        let mut q = r("Recieve it teh ");
        q.fix = true;
        let f = answer_for(&q).fix.unwrap();
        assert_eq!((f.typed.as_str(), f.word.as_str(), f.back), ("teh", "the", 4));
        let mut q = r("Recieve");
        q.fix = true;
        assert_eq!(answer_for(&q).fix.unwrap().word, "Receive");
        // Not asked for: none.
        assert!(answer_for(&r("teh")).fix.is_none());
        // Every one of the dozen.
        for (w, right) in FIXES {
            let mut q = r(&format!("x {w} "));
            q.fix = true;
            assert_eq!(answer_for(&q).fix.map(|f| f.word), Some(right.to_string()), "{w}");
        }
    }

    fn c(text: &str, mode: CorrectMode) -> Correction {
        correct_for(&CorrectRequest { text: text.into(), mode, ..Default::default() })
    }

    #[test]
    fn corrects_a_sentence() {
        let a = c("i will definately recieve teh message tommorow.", CorrectMode::Fix);
        assert_eq!(a.text, "I will definitely receive the message tomorrow.");
        let kinds: Vec<&str> = a.edits.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["case", "slip_nonword", "slip_nonword", "slip_nonword", "slip_nonword"]);
        assert_eq!((a.edits[0].start, a.edits[0].end, a.edits[0].replacement.as_str()), (0, 1, "I"));
        // the edits are for the sentence asked about
        assert_eq!(apply_edits("i will definately recieve teh message tommorow.", &a.edits), a.text);
        // a misspelt first word: one edit, the capital kept
        let a = c("teh cat", CorrectMode::Fix);
        assert_eq!((a.text.as_str(), a.edits.len(), a.edits[0].kind.as_str()), ("The cat", 1, "slip_nonword"));
        // a lone i in the middle
        assert_eq!(c("Then i left.", CorrectMode::Fix).text, "Then I left.");
        // nothing to fix: no edits
        let a = c("The cat sat on the mat.", CorrectMode::Fix);
        assert!(a.edits.is_empty() && a.text == "The cat sat on the mat.");
        // characters, not bytes: a Greek sentence is left alone, and offsets after it count characters
        assert!(c("Καλημέρα σας.", CorrectMode::Fix).edits.is_empty());
        let a = c("Καλημέρα, teh cat", CorrectMode::Fix);
        assert_eq!((a.edits[0].start, a.edits[0].end), (10, 13));
    }

    #[test]
    fn improves_a_sentence() {
        let a = c("That was a very good meeting and a lot of people came.", CorrectMode::Improve);
        assert_eq!(a.text, "That was a great meeting and many people came.");
        assert!(a.edits.iter().all(|e| e.kind == "other"));
        // fix edits stay, and a phrase that overlaps one is left
        let a = c("teh kind of thing.", CorrectMode::Improve);
        assert_eq!(a.text, "The somewhat thing.");
        assert_eq!(a.edits.len(), 2);
        assert!(c("A fine day.", CorrectMode::Improve).edits.is_empty());
        // the same sentence under fix has no phrase edits
        assert!(c("a very good day.", CorrectMode::Fix).edits.len() == 1);
    }

    #[test]
    fn is_the_same_every_time() {
        let q = r("Please let me know about the meet");
        assert_eq!(answer_for(&q), answer_for(&q));
    }
}
