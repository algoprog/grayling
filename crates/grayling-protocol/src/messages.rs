//! The types of docs/protocol.md: every request, answer and event. Unknown fields are ignored on both sides; names are snake_case;
//! times are milliseconds since 1970.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The protocol's number. A host serves clients of its own protocol and the one before.
pub const PROTOCOL: u32 = 1;
/// The protocols a host of this version speaks.
pub const PROTOCOLS: [u32; 1] = [1];
/// The longest line, in bytes (without the line feed).
pub const MAX_LINE: usize = 8 * 1024 * 1024;

/// A request's id: a number or a string, of the client's choosing.
pub type Id = Value;

// ---- errors ------------------------------------------------------------------------------------------------------------

/// The codes of `{"error": {"code", "message"}}`.
pub mod code {
    pub const OP: &str = "op";
    pub const BAD: &str = "bad";
    pub const PROTOCOL: &str = "protocol";
    pub const REPLACED: &str = "replaced";
    pub const BUSY: &str = "busy";
    pub const CANNOT: &str = "cannot";
    pub const FAILED: &str = "failed";
    pub const HELLO: &str = "hello";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireError {
    pub code: String,
    pub message: String,
}

impl WireError {
    pub fn new(code: &str, message: impl Into<String>) -> WireError {
        WireError { code: code.to_string(), message: message.into() }
    }
    pub fn bad(message: impl Into<String>) -> WireError {
        WireError::new(code::BAD, message)
    }
    pub fn cannot(message: impl Into<String>) -> WireError {
        WireError::new(code::CANNOT, message)
    }
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for WireError {}

// ---- lines -------------------------------------------------------------------------------------------------------------

/// An answer line: the id, then the fields of `body` (an object, or nothing).
pub fn answer_line(id: &Id, body: Value) -> String {
    let mut m = Map::new();
    m.insert("id".into(), id.clone());
    if let Value::Object(b) = body {
        for (k, v) in b {
            if k != "id" {
                m.insert(k, v);
            }
        }
    }
    Value::Object(m).to_string()
}

/// An error line. `id` is null when the request had none that could be read; `extra` is put beside the error (the error
/// `protocol` has `"protocols": [1]` there).
pub fn error_line(id: Option<&Id>, e: &WireError, extra: Option<(&str, Value)>) -> String {
    let mut m = Map::new();
    m.insert("id".into(), id.cloned().unwrap_or(Value::Null));
    m.insert("error".into(), serde_json::to_value(e).unwrap_or(Value::Null));
    if let Some((k, v)) = extra {
        m.insert(k.into(), v);
    }
    Value::Object(m).to_string()
}

/// `{"id", "none": why}`
pub fn none_line(id: &Id, why: &str) -> String {
    answer_line(id, serde_json::json!({ "none": why }))
}

// ---- versions ----------------------------------------------------------------------------------------------------------

/// Compares two versions such as `0.124.0` and `0.2.0-rc1`: the numbers in order (a missing one is 0), and with all equal a
/// version with a suffix (`-rc1`) is older than the plain one.
pub fn version_cmp(a: &str, b: &str) -> Ordering {
    fn split(v: &str) -> (Vec<u64>, bool) {
        let v = v.trim().trim_start_matches('v');
        let (core, suffix) = match v.find(['-', '+']) {
            Some(i) => (&v[..i], v[i..].starts_with('-')),
            None => (v, false),
        };
        (core.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect(), suffix)
    }
    let (x, xs) = split(a);
    let (y, ys) = split(b);
    for i in 0..x.len().max(y.len()) {
        match x.get(i).copied().unwrap_or(0).cmp(&y.get(i).copied().unwrap_or(0)) {
            Ordering::Equal => {}
            o => return o,
        }
    }
    ys.cmp(&xs)
}

// ---- hello -------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    pub client: String,
    #[serde(default)]
    pub instance: String,
    #[serde(default)]
    pub version: String,
    /// The version of the `grayling` program the client would start.
    #[serde(default)]
    pub engine: String,
}

impl Hello {
    /// The checks of `client` (letters, digits `.` `_` `-`, 1 to 40), `instance` (at most 100 characters, none a control) and
    /// `version` (at most 64).
    pub fn check(&self) -> Result<(), String> {
        let c = &self.client;
        if c.is_empty() || c.len() > 40 || !c.chars().all(|x| x.is_ascii_alphanumeric() || matches!(x, '.' | '_' | '-')) {
            return Err("client: letters, digits, '.', '_' and '-', at most 40".into());
        }
        if self.instance.chars().count() > 100 || self.instance.chars().any(char::is_control) {
            return Err("instance: at most 100 characters, none of them control characters".into());
        }
        if self.version.chars().count() > 64
            || self.version.chars().any(char::is_control)
            || self.engine.chars().count() > 64
            || self.engine.chars().any(char::is_control)
        {
            return Err("version and engine: at most 64 characters".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HelloAnswer {
    pub protocol: u32,
    pub engine: String,
    pub pid: u32,
}

// ---- suggestions -------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    Chat,
    Doc,
    #[default]
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Want {
    #[default]
    All,
    Fix,
}

/// The fields of the engine's `Request` (crates/grayling/src/api.rs), and `tab`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SuggestRequest {
    pub surface: Surface,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prev: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    pub apart: bool,
    /// The text is only what the client could put together (the Linux input method in a box whose program says no text): it may begin in the
    /// middle of the box's text. Older hosts ignore it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
    pub want: Want,
    pub fix: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub precision: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switch: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typed_words: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_words: Option<i64>,
    /// `false`: the word is chosen by the models alone, not also among the commonest words of the language that begin with the letters
    /// typed (the host has the word list and uses it unless told not to; inside a text it is not used).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<bool>,
    /// Added by the host (fitted for the client); a client's own is replaced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theta: Option<BTreeMap<String, f64>>,
    /// A text box or browser tab: a newer request of the tab drops the one before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plan {
    Mix,
    Llm,
    Slm,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FixAnswer {
    pub back: usize,
    pub typed: String,
    pub word: String,
    pub conf: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Millis {
    #[serde(default)]
    pub total: f64,
    #[serde(default)]
    pub llm: f64,
    #[serde(default)]
    pub slm: f64,
}

/// The engine's `Answer`. Fields this copy does not know are kept in `extra` and sent on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub word: String,
    #[serde(default)]
    pub next: String,
    pub conf: f64,
    #[serde(default)]
    pub conf_next: f64,
    pub theta: f64,
    pub show: bool,
    #[serde(default)]
    pub show_next: bool,
    pub plan: Plan,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<FixAnswer>,
    #[serde(default)]
    pub rows: usize,
    #[serde(default)]
    pub ms: Millis,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// What a suggestion came to: an answer, or why not (`starting`, `dropped`, `memory`, `failed`, `off`, `elsewhere`).
#[derive(Debug, Clone, PartialEq)]
pub enum Suggestion {
    Answer(Box<Answer>),
    None(String),
}

// ---- whole-sentence correction -------------------------------------------------------------------------------------------

/// What `correct` is asked to do with the sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CorrectMode {
    /// Every mistake of the sentence at once, with the fewest changes; each change is shown only when the model is sure of it (the per-edit
    /// gate, docs/suggestions.md).
    #[default]
    Fix,
    /// A clearer, more natural rewrite, on request only: the rewrite as a whole, not gated.
    Improve,
}

/// `correct`: the sentence the person has just finished. `text` is the sentence (at most 400 characters; a longer one is refused as
/// `bad`), from the previous sentence's end or the start of the box.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CorrectRequest {
    pub text: String,
    /// The text before the sentence in the box, as context. The present model reads the sentence alone: it is accepted and not used yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    pub mode: CorrectMode,
    /// The language the sentence is in, when the client knows it (`en`, `el`, `de-AT`: the part before the first `-` or `_` is read). A language the
    /// model was not trained on is answered `nothing to fix`. Without it any language is tried.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// A text box or browser tab: a newer `correct` or `suggest` of the box drops the one before (answered `dropped`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<String>,
}

/// One change: the characters `start..end` (counted in characters, not bytes; `end` excluded) of the request's `text` become `replacement`
/// (empty: deleted; `start == end`: inserted). Edits are in order, do not overlap, and are given for the **request's** text: applying all of
/// them from the last to the first gives the answer's `text`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrectEdit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
    /// `case`, `punct`, `slip_nonword`, `slip_word`, `word_ins`, `word_del` or `other`.
    pub kind: String,
}

/// The answer to `correct` (fix: the shown changes; improve: the rewrite, with the word-level changes it makes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    /// The sentence with every edit applied (fix), or the rewrite (improve).
    pub text: String,
    pub edits: Vec<CorrectEdit>,
    #[serde(default)]
    pub ms: Millis,
}

/// What `correct` came to: a correction, or why not: `off`, `no language model`, `nothing to fix`, `busy`, and as for `suggest`
/// `starting`, `dropped`, `failed`, `memory`.
#[derive(Debug, Clone, PartialEq)]
pub enum Corrected {
    Correction(Box<Correction>),
    None(String),
}

/// The longest sentence `correct` takes, in characters.
pub const CORRECT_MAX_CHARS: usize = 400;

/// The text with `edits` (offsets in characters of `text`, in order, not overlapping) applied: the answer's `text`. An edit that does not fit
/// (out of range, or overlapping the one before) is left out.
pub fn apply_edits(text: &str, edits: &[CorrectEdit]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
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

/// `session` `{"session", "texts": [..], "own"?: [..]}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionFeed {
    pub session: String,
    #[serde(default)]
    pub texts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<Vec<bool>>,
}

// ---- settings ----------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LlmMode {
    Auto,
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quant {
    Q8,
    Q4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Schedule {
    Nightly,
    Weekly,
    Manual,
}

/// Shared by every client, kept in `<data>/settings.json` (only what differs from the default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub llm: LlmMode,
    pub quant: Quant,
    /// 0–32 (0: chosen from the computer's cores)
    pub threads: u32,
    pub personalise: bool,
    pub schedule: Schedule,
    /// 1–16
    pub user_weight: u32,
    /// 0–64
    pub train_threads: u32,
    pub train_gpu: bool,
    /// Where downloads come from: empty (`https://huggingface.co`), or the `https://` address of a mirror of Hugging Face (at most
    /// [`MIRROR_MAX`] characters). It wins over the `HF_ENDPOINT` variable. Every file is checked against its pinned size and SHA-256,
    /// so a mirror cannot change what is used.
    pub mirror: String,
}

/// The longest download address of the settings.
pub const MIRROR_MAX: usize = 200;

/// A download address of the settings: empty, or `https://` and a host, with no space or control character, at most [`MIRROR_MAX`] long.
pub fn check_mirror(v: &str) -> Result<(), String> {
    let bad = || Err(format!("mirror: empty, or an https:// address of at most {MIRROR_MAX} characters, without spaces"));
    if v.is_empty() {
        return Ok(());
    }
    let Some(rest) = v.strip_prefix("https://") else { return bad() };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if v.chars().count() > MIRROR_MAX || !v.chars().all(|c| c.is_ascii_graphic()) || host.is_empty() || host.starts_with(['.', ':', '@']) {
        return bad();
    }
    Ok(())
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            llm: LlmMode::Auto,
            quant: Quant::Q8,
            threads: 0,
            personalise: true,
            schedule: Schedule::Nightly,
            user_weight: 4,
            train_threads: 0,
            train_gpu: true,
            mirror: String::new(),
        }
    }
}

impl Settings {
    /// `patch` laid over `self`, every field checked (the error names it). Unknown fields are refused: a setting that is
    /// misspelled must not be taken for one that was kept. Nothing changes when one is wrong.
    pub fn merged(&self, patch: &Value) -> Result<Settings, String> {
        let Value::Object(p) = patch else { return Err("settings: send an object with the settings to change".into()) };
        let mut s = self.clone();
        let whole = |k: &str, v: &Value, lo: u64, hi: u64| -> Result<u32, String> {
            match v.as_u64() {
                Some(n) if (lo..=hi).contains(&n) && !v.is_f64() => Ok(n as u32),
                _ => Err(format!("{k}: a whole number from {lo} to {hi}")),
            }
        };
        let flag = |k: &str, v: &Value| v.as_bool().ok_or_else(|| format!("{k}: true or false"));
        let word = |k: &str, v: &Value, allowed: &[&str]| -> Result<String, String> {
            match v.as_str() {
                Some(t) if allowed.contains(&t) => Ok(t.to_string()),
                _ => Err(format!("{k}: one of {}", allowed.join(", "))),
            }
        };
        for (k, v) in p {
            match k.as_str() {
                "llm" => s.llm = serde_json::from_value(Value::String(word(k, v, &["auto", "on", "off"])?)).map_err(|e| e.to_string())?,
                "quant" => s.quant = serde_json::from_value(Value::String(word(k, v, &["q8", "q4"])?)).map_err(|e| e.to_string())?,
                "schedule" => {
                    s.schedule =
                        serde_json::from_value(Value::String(word(k, v, &["nightly", "weekly", "manual"])?)).map_err(|e| e.to_string())?
                }
                "threads" => s.threads = whole(k, v, 0, 32)?,
                "user_weight" => s.user_weight = whole(k, v, 1, 16)?,
                "train_threads" => s.train_threads = whole(k, v, 0, 64)?,
                "personalise" => s.personalise = flag(k, v)?,
                "train_gpu" => s.train_gpu = flag(k, v)?,
                "mirror" => match v.as_str() {
                    Some(t) => {
                        check_mirror(t)?;
                        s.mirror = t.to_string();
                    }
                    None => {
                        return Err(format!("mirror: empty, or an https:// address of at most {MIRROR_MAX} characters, without spaces"));
                    }
                },
                _ => return Err(format!("{k}: not a setting")),
            }
        }
        Ok(s)
    }

    /// Only what differs from the default (what is kept in `settings.json`).
    pub fn diff(&self) -> Map<String, Value> {
        let (a, d) = (serde_json::to_value(self).unwrap_or_default(), serde_json::to_value(Settings::default()).unwrap_or_default());
        let mut out = Map::new();
        if let (Value::Object(a), Value::Object(d)) = (a, d) {
            for (k, v) in a {
                if d.get(&k) != Some(&v) {
                    out.insert(k, v);
                }
            }
        }
        out
    }

    /// Settings as they are kept, read leniently: a field that is no longer valid reads as its default.
    pub fn from_kept(v: &Value) -> Settings {
        let mut s = Settings::default();
        if let Value::Object(m) = v {
            for (k, x) in m {
                let one = Value::Object(Map::from_iter([(k.clone(), x.clone())]));
                if let Ok(n) = s.merged(&one) {
                    s = n;
                }
            }
        }
        s
    }
}

// ---- status ------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Waiting,
    SettingUp,
    Starting,
    Ready,
    Failed,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LlmState {
    Off,
    Starting,
    Ready,
    Memory,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmStatus {
    pub state: LlmState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub need_mb: Option<u64>,
}

impl LlmStatus {
    pub fn of(state: LlmState) -> LlmStatus {
        LlmStatus { state, detail: None, free_mb: None, total_mb: None, need_mb: None }
    }
    pub fn with(state: LlmState, detail: impl Into<String>) -> LlmStatus {
        LlmStatus { detail: Some(detail.into()), ..LlmStatus::of(state) }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelStatus {
    /// `base` or `personal`
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trained_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub languages: Option<BTreeMap<String, u64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrainState {
    Idle,
    Waiting,
    Running,
    Paused,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainProgress {
    pub done: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    /// `cpu`, `cuda` or `mps`
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrainingStatus {
    pub state: TrainState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<TrainProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<Device>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_gpu: Option<String>,
}

impl TrainingStatus {
    pub fn idle() -> TrainingStatus {
        TrainingStatus {
            state: TrainState::Idle,
            progress: None,
            started_at: None,
            last_at: None,
            next: None,
            detail: None,
            device: None,
            no_gpu: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub requests: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p50_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p90_ms: Option<u64>,
}

/// What is being downloaded while the state is `setting-up`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SetupWhat {
    /// The small model.
    Small,
    /// The language model's file.
    Llm,
    /// llama.cpp.
    Llama,
}

/// The download under way, in bytes: the numbers beside the status's `detail` text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupStatus {
    pub what: SetupWhat,
    pub done: u64,
    pub total: u64,
}

/// What the host and llama-server hold in memory (resident, in MB).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryStatus {
    pub host_mb: u64,
    pub llm_mb: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// While something is downloaded: which, and how many bytes of how many.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<SetupStatus>,
    /// Refreshed at most every 5 s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemoryStatus>,
    pub llm: LlmStatus,
    /// Whole-sentence correction (`correct`): `ready` when a correction can be answered now (the language model runs with its adapter);
    /// else `off`, `starting`, `memory` or `failed`, with the reason in `detail`. Absent from a host that has no such thing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correct: Option<LlmStatus>,
    pub model: ModelStatus,
    pub training: TrainingStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<Stats>,
    /// This client's.
    pub usage: Usage,
    /// This client's.
    pub thresholds: Thresholds,
    /// How many words are kept as typed.
    pub kept: u64,
    pub engine: String,
}

/// The `state` answer and the `state` event's body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateAnswer {
    pub settings: Settings,
    pub status: Status,
}

// ---- counts ------------------------------------------------------------------------------------------------------------

/// The most one `usage` may add to each count.
pub const USAGE_CAP: u64 = 5000;
/// The bins of how sure a guess was, that judged guesses are counted in.
pub const BINS: usize = 40;

macro_rules! counts {
    ($($f:ident),* $(,)?) => {
        /// What suggestions did, as counts only (never any text).
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct Counts { $(pub $f: u64,)* }

        impl Counts {
            pub const KEYS: &'static [&'static str] = &[$(stringify!($f)),*];

            pub fn add(&mut self, o: &Counts) { $(self.$f += o.$f;)* }

            /// A body's counts, checked: whole numbers from 0 to 5000, only the counts known. A missing count is 0.
            pub fn from_map(m: &Map<String, Value>) -> Result<Counts, String> {
                let mut c = Counts::default();
                for (k, v) in m {
                    match k.as_str() {
                        $(stringify!($f) => {
                            c.$f = match v.as_u64() {
                                Some(n) if n <= USAGE_CAP => n,
                                _ => return Err(format!("{k}: a whole number from 0 to {USAGE_CAP}")),
                            };
                        })*
                        other => return Err(format!("{other}: not a count ({})", Counts::KEYS.join(", "))),
                    }
                }
                Ok(c)
            }
        }
    };
}

counts!(
    shown,
    taken,
    typed_through,
    wrong,
    saved,
    typed_chars,
    mid_shown,
    mid_taken,
    mid_through,
    mid_wrong,
    mid_saved,
    fix_shown,
    fix_taken,
    fix_kept
);

/// Judged guesses by how sure they were: how many in each of the 40 bins, and how many of them were right.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bins {
    pub right: Vec<u64>,
    pub total: Vec<u64>,
}

pub type Judged = BTreeMap<String, Bins>;

/// `usage` `{"counts": {…}, "judged"?: {plan: {"right": [40], "total": [40]}}}`, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageReport {
    pub counts: Counts,
    pub judged: Judged,
}

impl UsageReport {
    pub fn parse(body: &Value) -> Result<UsageReport, String> {
        let counts = match body.get("counts") {
            None | Some(Value::Null) => Counts::default(),
            Some(Value::Object(m)) => Counts::from_map(m)?,
            Some(_) => return Err("counts: send an object".into()),
        };
        let mut judged = Judged::new();
        match body.get("judged") {
            None | Some(Value::Null) => {}
            Some(Value::Object(m)) => {
                for (plan, b) in m {
                    if !matches!(plan.as_str(), "mix" | "llm" | "slm") {
                        return Err(format!("judged.{plan}: not one of mix, llm, slm"));
                    }
                    let bins: Bins =
                        serde_json::from_value(b.clone()).map_err(|_| format!("judged.{plan}: {{right: [{BINS}], total: [{BINS}]}}"))?;
                    if bins.right.len() != BINS
                        || bins.total.len() != BINS
                        || bins.right.iter().zip(&bins.total).any(|(r, t)| r > t || *t > USAGE_CAP)
                    {
                        return Err(format!("judged.{plan}: {BINS} whole numbers each, right at most total, total at most {USAGE_CAP}"));
                    }
                    judged.insert(plan.clone(), bins);
                }
            }
            Some(_) => return Err("judged: send an object".into()),
        }
        Ok(UsageReport { counts, judged })
    }
}

/// Counts since `since` (ms), today (the local day) and the last 7, 30 and 365 days (`week`, `month`, `year`: today and the 6, 29 or
/// 364 days before). `month` and `year` are 0 counts in a message from a host that does not send them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub since: u64,
    pub total: Counts,
    pub today: Counts,
    pub week: Counts,
    #[serde(default)]
    pub month: Counts,
    #[serde(default)]
    pub year: Counts,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thresholds {
    pub judged: u64,
    pub needed: u64,
    pub fitted: bool,
}

// ---- learning, claims, adopting ----------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LearnAction {
    Now,
    Pause,
    Stop,
    Forget,
}

/// `provide` `{"on", "typed_at"}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provide {
    pub on: bool,
    #[serde(default)]
    pub typed_at: u64,
}

/// `texts` `{"ref", "user", "agent", "doc", "fresh"}` or `{"ref", "error"}`: a provider has written its texts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextsReply {
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(default)]
    pub user: u64,
    #[serde(default)]
    pub agent: u64,
    #[serde(default)]
    pub doc: u64,
    #[serde(default)]
    pub fresh: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A program that shows suggestions of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wm_class: Option<String>,
}

/// `adopt`: what an earlier Hydor kept for itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Adopt {
    pub usage: Option<Value>,
    pub judged: Option<Value>,
    pub kept: Option<Value>,
    pub settings: Option<Value>,
    pub personal: Option<String>,
    pub llama: Option<String>,
    pub venv: Option<String>,
    pub venv_gpu: Option<String>,
    pub models: Option<Vec<String>>,
}

// ---- the host itself ---------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientInfo {
    pub client: String,
    pub instance: String,
    pub version: String,
    pub since: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Info {
    pub pid: u32,
    pub engine: String,
    pub data: String,
    pub cache: String,
    pub clients: Vec<ClientInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub llama_pid: Option<u32>,
    pub log: String,
}

/// `<data>/engine.json`, for people who look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineFile {
    pub pid: u32,
    pub engine: String,
    pub protocol: u32,
    pub socket: String,
}

// ---- events ------------------------------------------------------------------------------------------------------------

/// `{"event": "texts", …}`: write the texts for a learning run to `file`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextsEvent {
    #[serde(rename = "ref")]
    pub reference: String,
    pub file: String,
    pub since: u64,
    pub until: u64,
    pub fresh_since: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    State(Box<StateAnswer>),
    Claims(Vec<App>),
    Texts(TextsEvent),
    /// An event of a newer host: its name, and the whole message.
    Other(String, Value),
}

impl Event {
    pub fn to_value(&self) -> Value {
        let mut v = match self {
            Event::State(s) => serde_json::to_value(s.as_ref()).unwrap_or_default(),
            Event::Claims(a) => serde_json::json!({ "apps": a }),
            Event::Texts(t) => serde_json::to_value(t).unwrap_or_default(),
            Event::Other(_, v) => return v.clone(),
        };
        let name = match self {
            Event::State(_) => "state",
            Event::Claims(_) => "claims",
            _ => "texts",
        };
        if let Value::Object(m) = &mut v {
            m.insert("event".into(), name.into());
        }
        v
    }

    pub fn to_line(&self) -> String {
        self.to_value().to_string()
    }

    pub fn from_value(v: Value) -> Option<Event> {
        let name = v.get("event")?.as_str()?.to_string();
        Some(match name.as_str() {
            "state" => serde_json::from_value(v.clone()).map(|s| Event::State(Box::new(s))).unwrap_or(Event::Other(name, v)),
            "claims" => match serde_json::from_value::<Vec<App>>(v.get("apps").cloned().unwrap_or_default()) {
                Ok(a) => Event::Claims(a),
                Err(_) => Event::Other(name, v),
            },
            "texts" => serde_json::from_value(v.clone()).map(Event::Texts).unwrap_or(Event::Other(name, v)),
            _ => Event::Other(name, v),
        })
    }
}

/// The events a client may ask to watch.
pub const EVENTS: [&str; 3] = ["state", "claims", "texts"];

// ---- requests ----------------------------------------------------------------------------------------------------------

/// A line that is a request: its id, its op, and the whole object.
#[derive(Debug, Clone)]
pub struct Frame {
    pub id: Id,
    pub op: String,
    pub body: Value,
}

/// Why a line is not a request: the error to answer with, and the id when one could be read.
#[derive(Debug, Clone)]
pub struct Refused {
    pub id: Option<Id>,
    pub error: WireError,
}

impl Frame {
    pub fn parse(line: &str) -> Result<Frame, Refused> {
        let body: Value = serde_json::from_str(line).map_err(|_| Refused { id: None, error: WireError::bad("not JSON") })?;
        let Value::Object(m) = &body else { return Err(Refused { id: None, error: WireError::bad("a request is a JSON object") }) };
        let id = match m.get("id") {
            Some(v @ (Value::Number(_) | Value::String(_))) => v.clone(),
            _ => return Err(Refused { id: None, error: WireError::bad("id: a number or a string") }),
        };
        let Some(op) = m.get("op").and_then(Value::as_str) else {
            return Err(Refused { id: Some(id), error: WireError::bad("op: the name of the request") });
        };
        Ok(Frame { op: op.to_string(), id, body })
    }
}

#[derive(Debug, Clone)]
pub enum Request {
    Hello(Hello),
    Warm,
    /// Try again now: the failures that stand are forgotten, and setting up and the language model's download start at once.
    Retry,
    Suggest(Box<SuggestRequest>),
    Correct(Box<CorrectRequest>),
    Cancel {
        target: Id,
    },
    Session(SessionFeed),
    State,
    Set {
        settings: Value,
    },
    Watch {
        events: Vec<String>,
    },
    Usage(Box<UsageReport>),
    UsageReset,
    Keep {
        word: String,
    },
    KeptForget,
    Learn {
        action: LearnAction,
    },
    Provide(Provide),
    Texts(TextsReply),
    Claim {
        apps: Vec<App>,
    },
    Adopt(Box<Adopt>),
    Info,
    /// `if_alone`: the host ends only when the asking connection is the only one.
    Stop {
        if_alone: bool,
    },
    Replace {
        engine: String,
    },
}

impl Request {
    /// The request of a frame: the error `op` for a name that is not known, `bad` for fields that do not fit.
    pub fn from_frame(f: Frame) -> Result<Request, WireError> {
        fn fields<T: serde::de::DeserializeOwned>(op: &str, body: Value) -> Result<T, WireError> {
            serde_json::from_value(body).map_err(|e| WireError::bad(format!("{op}: {e}")))
        }
        let op = f.op.clone();
        let body = f.body;
        Ok(match op.as_str() {
            "hello" => Request::Hello(fields(&op, body)?),
            "warm" => Request::Warm,
            "retry" => Request::Retry,
            "suggest" => Request::Suggest(Box::new(fields(&op, body)?)),
            "correct" => {
                let r: CorrectRequest = fields(&op, body)?;
                if r.text.chars().count() > CORRECT_MAX_CHARS {
                    return Err(WireError::bad(format!("correct: text is at most {CORRECT_MAX_CHARS} characters")));
                }
                Request::Correct(Box::new(r))
            }
            "cancel" => match body.get("target") {
                Some(t @ (Value::Number(_) | Value::String(_))) => Request::Cancel { target: t.clone() },
                _ => return Err(WireError::bad("cancel: target is the id of a request")),
            },
            "session" => Request::Session(fields(&op, body)?),
            "state" => Request::State,
            "set" => match body.get("settings") {
                Some(s) => Request::Set { settings: s.clone() },
                None => return Err(WireError::bad("set: settings")),
            },
            "watch" => {
                #[derive(Deserialize)]
                struct W {
                    events: Vec<String>,
                }
                let w: W = fields(&op, body)?;
                Request::Watch { events: w.events }
            }
            "usage" => Request::Usage(Box::new(UsageReport::parse(&body).map_err(WireError::bad)?)),
            "usage.reset" => Request::UsageReset,
            "keep" => {
                #[derive(Deserialize)]
                struct K {
                    word: String,
                }
                let k: K = fields(&op, body)?;
                Request::Keep { word: k.word }
            }
            "kept.forget" => Request::KeptForget,
            "learn" => {
                #[derive(Deserialize)]
                struct L {
                    action: LearnAction,
                }
                let l: L = fields(&op, body)?;
                Request::Learn { action: l.action }
            }
            "provide" => Request::Provide(fields(&op, body)?),
            "texts" => Request::Texts(fields(&op, body)?),
            "claim" => {
                #[derive(Deserialize)]
                struct C {
                    apps: Vec<App>,
                }
                let c: C = fields(&op, body)?;
                Request::Claim { apps: c.apps }
            }
            "adopt" => Request::Adopt(Box::new(fields(&op, body)?)),
            "info" => Request::Info,
            "stop" => {
                #[derive(Deserialize, Default)]
                #[serde(default)]
                struct S {
                    if_alone: bool,
                }
                let s: S = fields(&op, body)?;
                Request::Stop { if_alone: s.if_alone }
            }
            "replace" => {
                #[derive(Deserialize)]
                struct R {
                    engine: String,
                }
                let r: R = fields(&op, body)?;
                Request::Replace { engine: r.engine }
            }
            other => return Err(WireError::new(code::OP, format!("not a request: {other}"))),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions() {
        assert_eq!(version_cmp("0.2.0", "0.1.9"), Ordering::Greater);
        assert_eq!(version_cmp("0.124.0", "0.99.0"), Ordering::Greater);
        assert_eq!(version_cmp("1.0", "1.0.0"), Ordering::Equal);
        assert_eq!(version_cmp("0.2.0-rc1", "0.2.0"), Ordering::Less);
        assert_eq!(version_cmp("v0.2.0", "0.2.0"), Ordering::Equal);
    }

    #[test]
    fn a_usage_from_a_host_without_month_and_year_still_parses() {
        let old = json!({"since": 5, "total": {"shown": 9}, "today": {"shown": 1}, "week": {"shown": 3}});
        let u: Usage = serde_json::from_value(old).unwrap();
        assert_eq!((u.total.shown, u.today.shown, u.week.shown), (9, 1, 3));
        assert_eq!((u.month, u.year), (Counts::default(), Counts::default()));
        let new = json!({"since": 5, "total": {}, "today": {}, "week": {}, "month": {"shown": 4}, "year": {"shown": 6}});
        let u: Usage = serde_json::from_value(new).unwrap();
        assert_eq!((u.month.shown, u.year.shown), (4, 6));
        assert!(serde_json::to_value(&u).unwrap().get("year").is_some());
    }

    #[test]
    fn correct_requests_and_edits() {
        let f = Frame::parse(r#"{"id": 1, "op": "correct", "text": "i went teh store."}"#).unwrap();
        let Request::Correct(c) = Request::from_frame(f).unwrap() else { panic!() };
        assert_eq!((c.text.as_str(), c.mode, c.before, c.lang, c.tab), ("i went teh store.", CorrectMode::Fix, None, None, None));
        let f =
            Frame::parse(r#"{"id": 1, "op": "correct", "text": "A b.", "mode": "improve", "lang": "el", "tab": "t1", "before": "Hi. "}"#)
                .unwrap();
        let Request::Correct(c) = Request::from_frame(f).unwrap() else { panic!() };
        assert_eq!(
            (c.mode, c.lang.as_deref(), c.tab.as_deref(), c.before.as_deref()),
            (CorrectMode::Improve, Some("el"), Some("t1"), Some("Hi. "))
        );
        let long = "x".repeat(CORRECT_MAX_CHARS + 1);
        let f = Frame::parse(&format!(r#"{{"id": 1, "op": "correct", "text": "{long}"}}"#)).unwrap();
        assert_eq!(Request::from_frame(f).unwrap_err().code, "bad");
        let f = Frame::parse(r#"{"id": 1, "op": "correct", "text": "a", "mode": "shout"}"#).unwrap();
        assert_eq!(Request::from_frame(f).unwrap_err().code, "bad");
        let edit = |start, end, r: &str| CorrectEdit { start, end, replacement: r.into(), kind: "other".into() };
        assert_eq!(apply_edits("i went teh store.", &[edit(0, 1, "I"), edit(7, 10, "the")]), "I went the store.");
        assert_eq!(apply_edits("a b", &[edit(1, 1, ","), edit(2, 3, "")]), "a, ");
        // characters, not bytes
        assert_eq!(apply_edits("καλημερα", &[edit(5, 6, "έ")]), "καλημέρα");
        // an edit that does not fit is left out
        assert_eq!(apply_edits("abc", &[edit(2, 9, "x"), edit(0, 1, "y"), edit(0, 1, "z")]), "ybc");
    }

    #[test]
    fn frames_and_requests() {
        let f = Frame::parse(r#"{"id": 7, "op": "warm", "extra": [1]}"#).unwrap();
        assert!(matches!(Request::from_frame(f).unwrap(), Request::Warm));
        let f = Frame::parse(r#"{"id": 8, "op": "retry"}"#).unwrap();
        assert!(matches!(Request::from_frame(f).unwrap(), Request::Retry));
        let r = Frame::parse("garbage").unwrap_err();
        assert!(r.id.is_none() && r.error.code == "bad");
        let r = Frame::parse(r#"{"id": 3}"#).unwrap_err();
        assert_eq!(r.id, Some(json!(3)));
        let e = Request::from_frame(Frame::parse(r#"{"id": "a", "op": "nope"}"#).unwrap()).unwrap_err();
        assert_eq!(e.code, "op");
        let e = Request::from_frame(Frame::parse(r#"{"id": 1, "op": "cancel"}"#).unwrap()).unwrap_err();
        assert_eq!(e.code, "bad");
        let s =
            Request::from_frame(Frame::parse(r#"{"id": 1, "op": "suggest", "text": "hi", "tab": "t", "future": true}"#).unwrap()).unwrap();
        let Request::Suggest(s) = s else { panic!() };
        assert_eq!((s.text.as_str(), s.tab.as_deref()), ("hi", Some("t")));
    }

    #[test]
    fn stop_may_ask_to_be_alone() {
        let stop = |line: &str| Request::from_frame(Frame::parse(line).unwrap()).unwrap();
        assert!(matches!(stop(r#"{"id": 1, "op": "stop"}"#), Request::Stop { if_alone: false }));
        assert!(matches!(stop(r#"{"id": 1, "op": "stop", "if_alone": true}"#), Request::Stop { if_alone: true }));
        let e = Request::from_frame(Frame::parse(r#"{"id": 1, "op": "stop", "if_alone": "yes"}"#).unwrap()).unwrap_err();
        assert_eq!(e.code, "bad");
    }

    #[test]
    fn settings_are_checked() {
        let s = Settings::default();
        let n = s.merged(&json!({"threads": 32, "llm": "off", "train_gpu": false})).unwrap();
        assert_eq!((n.threads, n.llm, n.train_gpu), (32, LlmMode::Off, false));
        for bad in [
            json!({"threads": 33}),
            json!({"threads": -1}),
            json!({"threads": 1.5}),
            json!({"llm": "maybe"}),
            json!({"user_weight": 0}),
            json!({"train_threads": 65}),
            json!({"personalise": 1}),
            json!({"nope": true}),
            json!([1]),
        ] {
            assert!(s.merged(&bad).is_err(), "{bad}");
        }
        assert!(s.merged(&json!({"user_weight": 16, "train_threads": 64, "threads": 0})).is_ok());
        let kept = n.diff();
        assert_eq!(Value::Object(kept.clone()), json!({"threads": 32, "llm": "off", "train_gpu": false}));
        // A kept value that is no longer valid reads as its default.
        let back = Settings::from_kept(&json!({"threads": 99, "quant": "q4"}));
        assert_eq!((back.threads, back.quant), (0, Quant::Q4));
    }

    #[test]
    fn the_download_address_is_empty_or_https() {
        let s = Settings::default();
        assert_eq!(s.mirror, "");
        for ok in ["", "https://hf-mirror.com", "https://hf-mirror.com/", "https://mirror.example:8443/hf", "https://10.0.0.5/x?a=b"] {
            assert_eq!(s.merged(&json!({"mirror": ok})).unwrap().mirror, ok, "{ok}");
        }
        let long = format!("https://example.com/{}", "a".repeat(MIRROR_MAX));
        for bad in [
            json!({"mirror": "http://hf-mirror.com"}),
            json!({"mirror": "hf-mirror.com"}),
            json!({"mirror": "ftp://hf-mirror.com"}),
            json!({"mirror": "https://"}),
            json!({"mirror": "https:///x"}),
            json!({"mirror": "https://hf mirror.com"}),
            json!({"mirror": " https://hf-mirror.com"}),
            json!({"mirror": "https://hf-mirror.com\n"}),
            json!({"mirror": "https://hf-mirror.com/é"}),
            json!({"mirror": long}),
            json!({"mirror": 5}),
            json!({"mirror": null}),
        ] {
            assert!(s.merged(&bad).is_err(), "{bad}");
        }
        let exact = format!("https://example.com/{}", "a".repeat(MIRROR_MAX - "https://example.com/".len()));
        assert!(s.merged(&json!({"mirror": exact})).is_ok());
        // Kept only when it differs from the default, and read back.
        let n = s.merged(&json!({"mirror": "https://hf-mirror.com"})).unwrap();
        assert_eq!(Value::Object(n.diff()), json!({"mirror": "https://hf-mirror.com"}));
        assert_eq!(Settings::from_kept(&json!({"mirror": "http://nope"})).mirror, "");
    }

    #[test]
    fn counts_are_checked() {
        let ok = UsageReport::parse(&json!({"counts": {"shown": 5000, "fix_kept": 1}})).unwrap();
        assert_eq!((ok.counts.shown, ok.counts.fix_kept), (5000, 1));
        for bad in [
            json!({"counts": {"shown": 5001}}),
            json!({"counts": {"shown": -1}}),
            json!({"counts": {"shown": 1.5}}),
            json!({"counts": {"nope": 1}}),
            json!({"counts": []}),
        ] {
            assert!(UsageReport::parse(&bad).is_err(), "{bad}");
        }
        let bins = json!({"right": vec![0; 40], "total": vec![1; 40]});
        assert!(UsageReport::parse(&json!({"judged": {"mix": bins}})).is_ok());
        assert!(UsageReport::parse(&json!({"judged": {"other": bins}})).is_err());
        assert!(UsageReport::parse(&json!({"judged": {"mix": {"right": [1], "total": [1]}}})).is_err());
        assert_eq!(Counts::KEYS.len(), 14);
    }

    #[test]
    fn answers_keep_unknown_fields() {
        let a: Answer = serde_json::from_value(json!({"word": "lo", "next": "", "conf": 0.5, "conf_next": 0.0, "theta": 0.3, "show": true,
            "show_next": false, "plan": "mix", "rows": 3, "ms": {"total": 1.5, "llm": 0.5, "slm": 1.0}, "newer": {"x": 1}}))
        .unwrap();
        assert_eq!(a.extra.get("newer"), Some(&json!({"x": 1})));
        assert_eq!(serde_json::to_value(&a).unwrap()["newer"], json!({"x": 1}));
    }

    #[test]
    fn hello_names() {
        let h = |c: &str| Hello { protocol: 1, client: c.into(), instance: String::new(), version: "1".into(), engine: "1".into() };
        assert!(h("hydor").check().is_ok() && h("my-app_1.2").check().is_ok());
        assert!(h("").check().is_err() && h("a b").check().is_err() && h(&"x".repeat(41)).check().is_err());
    }

    #[test]
    fn events_round_trip() {
        let e = Event::Claims(vec![App { bundle: Some("com.hydor.app".into()), exe: Some("Hydor".into()), wm_class: None }]);
        assert_eq!(Event::from_value(serde_json::from_str(&e.to_line()).unwrap()), Some(e));
        assert!(matches!(Event::from_value(json!({"event": "later"})), Some(Event::Other(..))));
    }
}
