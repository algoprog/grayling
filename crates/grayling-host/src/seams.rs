//! The seams: what the host needs from the parts that are written apart (the stores of settings and counts, set-up and
//! downloads, learning runs, adopting what an earlier Hydor kept), as traits. `standins.rs` has a stand-in for each, and
//! `Parts` joins them. A part that lands later implements its trait and goes into `Parts`: nothing else in the host changes.
//!
//! Every method is called from the host's threads and must not block for long (a file write is fine); anything slow
//! (a download, a learning run) is started and reported through the hooks.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use grayling_protocol::messages::*;

use crate::memory::MemoryProbe;
use crate::worker::Brain;

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// A client: its name and instance (the key of its counts and its fitted thresholds).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Who {
    pub client: String,
    pub instance: String,
}

// ---- set-up ---------------------------------------------------------------------------------------------------------------

/// Thresholds: plan -> precision ("0.4") -> the confidence it needs (the engine's `Calibration`).
pub type Calibration = BTreeMap<String, BTreeMap<String, f64>>;

/// The personal small model, learned on this computer.
#[derive(Debug, Clone, PartialEq)]
pub struct Personal {
    pub dir: PathBuf,
    /// When it was learned (ms); changes when a new one takes its place, so that the engine loads it.
    pub trained_at: u64,
    pub tokens: Option<u64>,
    pub languages: Option<BTreeMap<String, u64>>,
}

/// What the small model needs, found.
#[derive(Debug, Clone, PartialEq)]
pub struct SetupPaths {
    /// The release folder of the small model.
    pub model_dir: PathBuf,
    /// The app's thresholds at precisions the release's own table does not list.
    pub calibration: Option<Calibration>,
    /// The app's thresholds for the whole-word confidence, in place of the release's table. `None` (a folder of one's own) means the
    /// confidence is measured along the decoded tokens (`word_conf` greedy), as the release's table was.
    pub calibration_marg: Option<Calibration>,
    pub personal: Option<Personal>,
    /// What the personal model is learnt from: the release's revision, or `dir:<path>` for a folder of one's own.
    pub base: String,
    /// The word list, when it is there (the engine finishes the word being typed from it; suggestions run without it).
    pub words: Option<PathBuf>,
}

impl SetupPaths {
    /// A release folder with nothing else known of it.
    pub fn new(model_dir: PathBuf) -> SetupPaths {
        let base = format!("dir:{}", model_dir.display());
        SetupPaths { model_dir, calibration: None, calibration_marg: None, personal: None, base, words: None }
    }

    /// The release the judged guesses are kept under (`local` for a folder of one's own).
    pub fn revision(&self) -> &str {
        if self.base.starts_with("dir:") { "local" } else { &self.base }
    }
}

/// llama.cpp's server and the language model's file, found.
#[derive(Debug, Clone, PartialEq)]
pub struct LlmFiles {
    pub binary: PathBuf,
    pub gguf: PathBuf,
}

/// The sentence-correction adapter and its gate, found (docs/suggestions.md, "Whole sentences").
#[derive(Debug, Clone, PartialEq)]
pub struct CorrectFiles {
    /// The LoRA adapter (a GGUF) for the language model.
    pub adapter: PathBuf,
    /// `gate.json`: the per-edit thresholds of the settings.
    pub gate: PathBuf,
    /// `vocab.bin`: the word list the gate tells a misspelling from a wrong word with.
    pub vocab: PathBuf,
}

/// Why something is not set up.
#[derive(Debug, Clone, PartialEq)]
pub struct Why(pub String);

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What `prepare` fetches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prepare {
    /// The small model (required).
    Small,
    /// llama.cpp and the language model's file of this size (a help, not a need).
    Llm(Quant),
    /// The word list beside the small model (a help, not a need).
    Words,
    /// The sentence-correction adapter, gate and word list (a help, not a need).
    Correct,
}

/// Progress text, shown as the status's detail.
pub type Progress = Arc<dyn Fn(String) + Send + Sync>;

pub trait Setup: Send + Sync + 'static {
    /// The small model is there: where. Else why not. Cheap: it is asked with every status.
    fn ready(&self) -> Result<SetupPaths, Why>;
    /// llama.cpp's server and the language model's file for `quant`, when both are there.
    fn llm_files(&self, quant: Quant) -> Option<LlmFiles>;
    /// Downloads what is missing, reporting progress. The future is dropped to stop it (so it must end what it started then).
    fn prepare(&self, what: Prepare, progress: Progress) -> BoxFuture<Result<(), String>>;
    /// The download address of the settings (empty: the usual one, or `HF_ENDPOINT`): the next download uses it. Called when the host
    /// starts and whenever the setting changes.
    fn set_mirror(&self, _mirror: &str) {}
    /// The sentence-correction adapter and its gate, when both are there (they sit beside the language model's file and are fetched with it).
    fn correct_files(&self) -> Option<CorrectFiles> {
        None
    }
    /// The sentence-correction model is published (its repository and revision are pinned), so that it can be fetched.
    fn correct_published(&self) -> bool {
        true
    }
    /// A set-up whose brain answers corrections whatever the language model does (the fake): the state `status.correct` has.
    fn correct_note(&self) -> Option<LlmStatus> {
        None
    }
    /// The sentence-correction files are published and not here yet (they are fetched with the language model).
    fn correct_missing(&self) -> bool {
        false
    }
    /// The word list is published and not here yet.
    fn words_missing(&self) -> bool {
        false
    }
    /// Why this system cannot run suggestions at all (checked before anything is downloaded).
    fn unsupported(&self) -> Option<String> {
        None
    }
    /// Why llama.cpp has no build for this system.
    fn llm_unsupported(&self) -> Option<String> {
        None
    }
    /// There is no language model here at all (a fake set-up): it is shown as off with this text, and never started.
    fn llm_absent(&self) -> Option<String> {
        None
    }
    /// About how many megabytes setting up downloads (what is missing now), with the language model of `quant` or without it. None:
    /// not known.
    fn download_mb(&self, _llm: Option<Quant>) -> Option<u64> {
        None
    }
    /// The bytes of the download under way, in bytes: which, how many, of how many. None: nothing, or not known.
    fn downloading(&self) -> Option<(grayling_protocol::messages::SetupWhat, u64, u64)> {
        None
    }
}

// ---- stores ---------------------------------------------------------------------------------------------------------------

/// Settings, counts, judged thresholds and kept words: JSON files written whole. Nothing here holds any text but the kept words.
pub trait Store: Send + Sync + 'static {
    fn settings(&self) -> Settings;
    fn save_settings(&self, s: &Settings) -> Result<(), String>;
    /// When word suggestions were first wanted (ms), or None: they set themselves up only from then on.
    fn used_at(&self) -> Option<u64>;
    fn mark_used(&self, at: u64);
    /// Adds counts and judged guesses (checked already) to this client's; its usage and thresholds now.
    fn add_usage(&self, who: &Who, report: &UsageReport) -> (Usage, Thresholds);
    fn usage(&self, who: &Who) -> (Usage, Thresholds);
    /// Starts this client's counts and judged guesses again.
    fn reset_usage(&self, who: &Who);
    /// The thresholds fitted to this client's writing for `precision` (plan -> confidence), when it has enough judged guesses.
    fn theta(&self, who: &Who, precision: f64) -> Option<BTreeMap<String, f64>>;
    /// Keeps a word as typed (checked: one word, lower case, 1–64 letters and apostrophes); how many are kept now.
    fn keep(&self, word: &str) -> u64;
    /// Whether a word is kept (the store's own normal form, NFC and lower case, applies).
    fn is_kept(&self, word: &str) -> bool;
    fn kept_count(&self) -> u64;
    fn forget_kept(&self);
}

// ---- learning -------------------------------------------------------------------------------------------------------------

/// What learning runs ask of the host.
pub trait LearnHooks: Send + Sync {
    /// Sends the `texts` event to a provider's connection; false when it is gone.
    fn send_texts(&self, conn: u64, event: TextsEvent) -> bool;
    /// Something in the status changed (progress, a state): the clients that watch it hear within 150 ms.
    fn changed(&self);
    /// The models must let go of the personal model's files (a new one is about to take their place).
    fn unload_models(&self);
    /// A new personal model is in place: the engine loads it.
    fn personal_changed(&self);
}

pub trait Learn: Send + Sync + 'static {
    /// Called once, before anything else.
    fn bind(&self, _hooks: Arc<dyn LearnHooks>) {}
    fn training(&self) -> TrainingStatus;
    /// Whether a learning run is going (the host does not end while one is).
    fn active(&self) -> bool;
    /// `now`, `pause`, `stop`, `forget`; an error is the reason it cannot (the error `cannot`).
    fn learn(&self, action: LearnAction) -> Result<(), String>;
    /// A client has texts to learn from (or no longer has).
    fn provide(&self, conn: u64, who: &Who, p: Provide);
    /// A provider wrote its texts, or could not.
    fn texts(&self, conn: u64, reply: TextsReply);
    /// A connection ended.
    fn disconnected(&self, conn: u64);
    /// The settings changed (learning turned off stops a run).
    fn settings_changed(&self, _old: &Settings, _new: &Settings) {}
    /// The host ends: stop the runs, which save their place.
    fn stop(&self) {}
    /// A suggestion or a `warm` was asked for: the person is typing (learning waits for them to be quiet).
    fn requested(&self) {}
    /// The host's list of processes it keeps (made with the service): a run's process id is kept there.
    fn attach_procs(&self, _procs: Arc<crate::procs::Procs>) {}
}

/// Adopting what an earlier Hydor kept for itself, once.
pub trait Adopter: Send + Sync + 'static {
    /// What was adopted, for the client `who` (its counts and judged guesses come to it); an error is the reason it could not (the
    /// error `cannot`).
    fn adopt(&self, who: &Who, what: &Adopt) -> Result<Vec<String>, String>;
}

// ---- the whole -----------------------------------------------------------------------------------------------------------

/// Makes the brain, on the engine's thread.
pub type BrainFactory = Box<dyn FnOnce() -> Box<dyn Brain> + Send>;

/// What the host is made of.
pub struct Parts {
    pub brain: BrainFactory,
    pub setup: Arc<dyn Setup>,
    pub store: Arc<dyn Store>,
    pub learn: Arc<dyn Learn>,
    pub adopt: Arc<dyn Adopter>,
    pub memory: Arc<dyn MemoryProbe>,
}
