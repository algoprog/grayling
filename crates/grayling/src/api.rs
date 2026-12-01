//! What a request and its answer look like (JSON, as clients send and get them).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Where a suggestion is asked for: a message to an assistant, a document, or any other text box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    Chat,
    Doc,
    #[default]
    Text,
}

/// Which models make a suggestion: both, the language model alone, the small model alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plan {
    Mix,
    Llm,
    Slm,
}

impl Plan {
    pub fn name(self) -> &'static str {
        match self {
            Plan::Mix => "mix",
            Plan::Llm => "llm",
            Plan::Slm => "slm",
        }
    }
}

/// What is wanted: the word at the caret and a fix of a word typed wrong, or the fix alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Want {
    #[default]
    All,
    Fix,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Request {
    pub surface: Surface,
    /// The text before the caret.
    pub text: String,
    /// Chat: the message being answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// Chat: the person's message before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prev: Option<String>,
    /// Doc: the text before the caret's paragraph.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// Chat: the session, whose earlier texts feed its cache (`Engine::session`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The text after the caret, when something stands there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The letters right after the caret are another word.
    pub apart: bool,
    pub want: Want,
    /// Look for a word typed wrong at the caret or just before it.
    pub fix: bool,
    /// How sure it must be to show: the share of shown suggestions meant to be right (0.2 when left out).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub precision: Option<f64>,
    /// Guess the word after it too (yes when left out).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<bool>,
    /// Mix in the session cache (yes when left out; chat only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache: Option<bool>,
    /// Choose per language between the language model alone and the mix (yes when left out).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switch: Option<bool>,
    /// How many words of the typed text, and of the reply or the document, are read (the load options', else 100).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typed_words: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_words: Option<i64>,
    /// Thresholds fitted to the person's writing, used for their plan in place of the release's ("mix", "llm", "slm").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theta: Option<BTreeMap<String, f64>>,
    /// Choose the word among the listed words that begin with the letters typed (a word list is loaded: `Engine::load_word_list`). Off
    /// when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<crate::words::WordsOptions>,
}

/// A word typed wrong, and the right one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FixAnswer {
    /// Where the word begins: how many UTF-16 units before the caret.
    pub back: usize,
    /// The word as it stands, with its letters after the caret.
    pub typed: String,
    pub word: String,
    pub conf: f64,
    /// It is still being typed, so `word` guesses its end too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Millis {
    pub total: f64,
    pub llm: f64,
    pub slm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    /// The rest of the word being typed (empty when it is complete), and the word after it with its leading space.
    pub word: String,
    pub next: String,
    /// The chance that `word` is right, and that `next` is, given `word`.
    pub conf: f64,
    pub conf_next: f64,
    /// The chance it needs to show.
    pub theta: f64,
    pub show: bool,
    pub show_next: bool,
    pub plan: Plan,
    /// The language guessed (a FLORES code such as eng_Latn), when it was sure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// The small model that answered: "base" or "personal" (none when the language model alone did).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<FixAnswer>,
    /// The rows of the models that were computed for the word.
    #[serde(default)]
    pub rows: usize,
    pub ms: Millis,
}

/// How an engine is loaded.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LoadOptions {
    /// How many of the language model's likeliest tokens are asked for.
    pub k: usize,
    pub typed_words: i64,
    pub context_words: i64,
    pub max_tokens: usize,
    /// How many sessions' earlier texts are kept.
    pub sessions: usize,
    /// Make ready to look for words typed wrong.
    pub fix: bool,
    /// How sure is measured: over all the spellings of the word ("marg") or along the decoded tokens ("greedy").
    pub word_conf: WordConf,
    pub marg_budget: usize,
    pub marg_min_mass: f64,
    /// Threads for the small model (0: chosen from the computer's cores).
    pub threads: usize,
}

impl Default for LoadOptions {
    fn default() -> Self {
        LoadOptions {
            k: 1000,
            typed_words: 100,
            context_words: 100,
            max_tokens: 8,
            sessions: 20,
            fix: false,
            word_conf: WordConf::Marg,
            marg_budget: 8,
            marg_min_mass: 0.002,
            threads: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WordConf {
    #[default]
    Marg,
    Greedy,
}

/// Thresholds: plan -> precision ("0.4") -> the confidence it needs.
pub type Calibration = BTreeMap<String, BTreeMap<String, f64>>;

/// What a load answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Loaded {
    /// "base" or "personal": the small model that answers where nothing says otherwise.
    pub model: String,
    /// The personal model's languages, with the person's tokens in each.
    pub languages: BTreeMap<String, u64>,
    /// Why the personal model could not be loaded (the published one works on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal_error: Option<String>,
}
