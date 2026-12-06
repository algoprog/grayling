//! Whole-sentence correction: the language model with the sentence-correction adapter (a LoRA of Qwen3.5-0.8B-Base, trained for Grayling)
//! is asked for the corrected sentence, and a per-edit gate keeps the changes it is sure of. docs/suggestions.md, "Whole sentences".
//!
//! - **Fix**: the research's prompt, greedy decoding, the answer aligned with the sentence word by word; each change is shown only when the
//!   summed log-probability of its own tokens reaches the threshold of its kind (`gate.json`, the 5 % setting by default), see [`gate`].
//! - **Improve**: the rewrite as a whole, no gate; it is dropped when it is in another language or its length is out of reason.
//!
//! This module has no network and no model: it is given the model's answer with its token log-probabilities ([`Completion`]), so that
//! the gate is tested against the Python's with recorded answers (tests/correct_golden.rs). `Engine::correct` asks the server for them.

pub mod diff;
pub mod gate;
pub mod vocab;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

pub use gate::{Thresholds, Tok};
pub use vocab::Words;

/// The longest sentence taken, in characters.
pub const MAX_CHARS: usize = 400;

/// The languages the adapter was trained on (ISO 639-1); a sentence the client says is in another one is left alone.
pub const LANGUAGES: [&str; 15] = ["en", "de", "es", "fr", "el", "it", "pt", "pl", "tr", "cs", "nl", "sv", "ru", "uk", "ro"];

const HEADER_FIX: &str = "Each text below is followed by its corrected version. The correction fixes spelling, grammar, punctuation and awkward wording with the fewest possible changes, keeps the meaning and the language, and leaves a text that is already correct exactly as it is.\n\n";
const HEADER_IMPROVE: &str = "Each text below is followed by an improved version. The improved version reads clearly and naturally, keeps the meaning, the language and the register (informal text stays informal), fixes any mistakes, and leaves a text that already reads well exactly as it is.\n\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Fix,
    Improve,
}

/// What is asked: the protocol's `CorrectRequest`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CorrectRequest {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    pub mode: Mode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
}

/// One change: characters `start..end` of the sentence become `replacement`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
    pub kind: String,
}

/// The protocol's `Correction`: `text` is the sentence with the edits applied, `edits` are for the sentence asked about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    pub text: String,
    pub edits: Vec<Edit>,
    pub ms: crate::api::Millis,
}

/// What the language model answered: the text, and its tokens with their log-probabilities.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Completion {
    pub content: String,
    pub tokens: Vec<Tok>,
}

/// The prompt: the instruction, then the sentence, then the word the answer follows (no examples; the adapter was trained on exactly this).
pub fn prompt(text: &str, mode: Mode) -> String {
    match mode {
        Mode::Fix => format!("{HEADER_FIX}Text: {text}\nCorrected:"),
        Mode::Improve => format!("{HEADER_IMPROVE}Text: {text}\nImproved:"),
    }
}

/// How many tokens the answer may have: the sentence's length in characters and 24 (at most 300), as in the research.
pub fn n_predict(text: &str) -> u32 {
    (text.chars().count() + 24).min(300) as u32
}

/// The settings of the gate, by the share of human-corrected test sentences they change (docs/suggestions.md).
pub const SETTINGS: [&str; 4] = ["1%", "2%", "3%", "5%"];
pub const DEFAULT_SETTING: &str = "5%";

/// The gate's file (`gate.json` of the release): the thresholds of each setting.
#[derive(Debug, Clone, PartialEq)]
pub struct GateFile {
    pub settings: BTreeMap<String, Thresholds>,
}

impl GateFile {
    pub fn parse(json: &str) -> Result<GateFile> {
        let v: serde_json::Value = serde_json::from_str(json)?;
        let s = v.get("settings").and_then(|s| s.as_object()).ok_or_else(|| Error::Model("gate.json has no settings".into()))?;
        let mut settings = BTreeMap::new();
        for (name, o) in s {
            let t = o.get("thresholds").ok_or_else(|| Error::Model(format!("gate.json: {name} has no thresholds")))?;
            let get = |k: &str| -> Result<Option<f64>> {
                match t.get(k) {
                    None | Some(serde_json::Value::Null) => Ok(None),
                    Some(x) => x.as_f64().map(Some).ok_or_else(|| Error::Model(format!("gate.json: {name}.{k} is not a number"))),
                }
            };
            settings.insert(
                name.clone(),
                Thresholds {
                    case: get("case")?,
                    punct: get("punct")?,
                    slip_nonword: get("slip_nonword")?,
                    slip_word: get("slip_word")?,
                    word_ins: get("word_ins")?,
                    word_del: get("word_del")?,
                    other: get("other")?,
                },
            );
        }
        if !settings.contains_key(DEFAULT_SETTING) {
            return Err(Error::Model(format!("gate.json has no {DEFAULT_SETTING} setting")));
        }
        Ok(GateFile { settings })
    }
}

/// Fix and improve, from the model's answers.
pub struct Corrector {
    gate: GateFile,
    setting: String,
    words: Words,
}

impl Corrector {
    pub fn new(gate: GateFile, words: Words) -> Corrector {
        Corrector { gate, setting: DEFAULT_SETTING.into(), words }
    }

    /// The setting in use (`1%`, `2%`, `3%`, `5%`); an unknown one is refused.
    pub fn set_setting(&mut self, name: &str) -> Result<()> {
        if !self.gate.settings.contains_key(name) {
            return Err(Error::Request(format!("the gate has no {name} setting")));
        }
        self.setting = name.to_string();
        Ok(())
    }

    pub fn setting(&self) -> &str {
        &self.setting
    }

    /// Whether the sentence is in a language the adapter was trained on, as far as the client says (no word: any).
    pub fn knows_language(lang: Option<&str>) -> bool {
        match lang {
            None => true,
            Some(l) => {
                let primary = l.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
                primary.is_empty() || LANGUAGES.contains(&primary.as_str())
            }
        }
    }

    /// The changes of a fix that the gate keeps (the sentence with them applied is `apply`).
    pub fn fix(&self, text: &str, c: &Completion) -> Vec<Edit> {
        let t = self.gate.settings.get(&self.setting).expect("checked at set_setting and parse");
        let answer = c.content.trim();
        gate::gated(text, answer, &c.tokens, t, &self.words)
            .into_iter()
            .map(|s| Edit { start: s.start, end: s.end, replacement: s.replacement, kind: s.kind.into() })
            .collect()
    }

    /// The rewrite of an improve, with its word-level changes, or nothing when it is not to be shown (another language, a length out of
    /// reason, nothing changed).
    pub fn improve(&self, text: &str, c: &Completion) -> Vec<Edit> {
        let answer = c.content.trim();
        if answer.is_empty() || answer == text.trim() || !gate::improve_guard(text, answer) {
            return Vec::new();
        }
        let all = gate::edits(text, answer, &c.tokens, &self.words);
        gate::shown(text, &all)
            .into_iter()
            .map(|s| Edit { start: s.start, end: s.end, replacement: s.replacement, kind: s.kind.into() })
            .collect()
    }
}

/// The text with the edits applied (offsets in characters; an edit that does not fit is left out).
pub fn apply(text: &str, edits: &[Edit]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut at = 0usize;
    for e in edits {
        if e.start < at || e.end < e.start || e.end > chars.len() {
            continue;
        }
        out.extend(&chars[at..e.start]);
        out.push_str(&e.replacement);
        at = e.end;
    }
    out.extend(&chars[at..]);
    out
}
