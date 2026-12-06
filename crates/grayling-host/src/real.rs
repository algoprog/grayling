//! The real brain: `grayling::Engine` behind the `Brain` trait (the cargo feature `engine`, on by default).
//!
//! The requests and answers are converted through JSON: the protocol's `SuggestRequest` and `Answer` have the same field names as
//! the engine's `Request` and `Answer` (crates/grayling/src/api.rs), by design, and fields one side does not know are ignored (the
//! protocol's `Answer` keeps them in `extra`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use grayling::api::WordConf;
use grayling::correct::{Corrector, GateFile, Words};
use grayling::llm::{LargeModel, LlamaClient};
use grayling::{Engine, Error, LoadOptions};
use grayling_protocol::messages::{Answer, CorrectRequest, Correction, SuggestRequest};

use crate::worker::{Brain, BrainError, BrainLoaded, LoadSpec};

/// How many of the language model's likeliest tokens are asked for, and how long llama-server may take to answer a prompt (the
/// engine's `LlamaClient` default: a hung server must not hold a keystroke, and the engine leaves it alone for a while after).
const LLM_TOP_K: usize = 1000;
const LLM_TIMEOUT: Duration = Duration::from_secs(2);

pub struct RealBrain {
    engine: Engine,
    /// The engine has a word list.
    words: bool,
}

impl RealBrain {
    pub fn new() -> RealBrain {
        RealBrain { engine: Engine::new(), words: false }
    }
}

impl Default for RealBrain {
    fn default() -> Self {
        RealBrain::new()
    }
}

/// A client of llama-server at `url` (None when it cannot be made: the engine goes on without the language model). `adapter`: the server
/// has the sentence-correction adapter in it, so every request says its scale.
fn llm(url: Option<&str>, adapter: bool) -> Option<Box<dyn LargeModel>> {
    let c = LlamaClient::new(url?, LLM_TOP_K, LLM_TIMEOUT).ok()?.with_adapter(adapter);
    Some(Box::new(c))
}

/// The gate and its word list, read from their files (None when either cannot be: there is no correction then, and suggestions go on).
fn corrector(gate: &std::path::Path, vocab: &std::path::Path) -> Result<Corrector, String> {
    let gate = std::fs::read_to_string(gate).map_err(|e| format!("{}: {e}", gate.display()))?;
    let words = std::fs::read(vocab).map_err(|e| format!("{}: {e}", vocab.display()))?;
    let gate = GateFile::parse(&gate).map_err(|e| e.to_string())?;
    Ok(Corrector::new(gate, Words::from_bytes(words).map_err(|e| e.to_string())?))
}

impl Brain for RealBrain {
    fn load(&mut self, spec: &LoadSpec) -> Result<BrainLoaded, String> {
        // The thresholds the release's table was measured for the confidence along the decoded tokens; the app's own table is for the
        // word's whole chance. A folder of one's own has no table of the second kind, so it is measured the first way.
        let word_conf = if spec.calibration_marg.is_some() { WordConf::Marg } else { WordConf::Greedy };
        let options = LoadOptions {
            fix: true,
            threads: spec.threads,
            word_conf,
            context_words: grayling_protocol::CONTEXT_WORDS,
            ..LoadOptions::default()
        };
        // (`Engine::load` replaces the language model with the one given, so it is given the one that runs now.)
        let loaded = self
            .engine
            .load(
                &spec.model_dir,
                spec.personal_dir.as_deref(),
                llm(spec.llm_url.as_deref(), spec.llm_adapter),
                &options,
                spec.calibration.as_ref(),
                spec.calibration_marg.as_ref(),
            )
            .map_err(|e| e.to_string())?;
        // (Sentence correction: the gate and its word list; when they cannot be read it is off, with the reason in the log.)
        self.engine.set_corrector(match spec.correct.as_ref().map(|(g, v)| corrector(g, v)) {
            Some(Ok(c)) => Some(c),
            Some(Err(e)) => {
                crate::log::line(&format!("sentence correction is off: {e}"));
                None
            }
            None => None,
        });
        // (A list that cannot be read is left out: the words are chosen by the models alone.)
        self.words = spec.words.as_deref().is_some_and(|p| self.engine.load_word_list(Some(p)).is_ok());
        if !self.words {
            let _ = self.engine.load_word_list(None);
        }
        Ok(BrainLoaded { model: loaded.model, languages: loaded.languages, personal_error: loaded.personal_error })
    }

    fn set_llm(&mut self, url: Option<&str>) {
        self.engine.set_llm(llm(url, false));
    }

    fn set_llm_adapter(&mut self, url: Option<&str>, adapter: bool) {
        self.engine.set_llm(llm(url, adapter));
    }

    fn correct(&mut self, req: &CorrectRequest, cancel: &AtomicBool) -> Result<Correction, BrainError> {
        let failed = |e: serde_json::Error| BrainError::Failed(e.to_string());
        let request: grayling::correct::CorrectRequest =
            serde_json::from_value(serde_json::to_value(req).map_err(failed)?).map_err(failed)?;
        let stop = || cancel.load(Ordering::Relaxed);
        match self.engine.correct(&request, Some(&stop)) {
            Ok(c) => serde_json::from_value(serde_json::to_value(c).map_err(failed)?).map_err(failed),
            Err(Error::Cancelled) => Err(BrainError::Cancelled),
            Err(Error::LlmUnavailable(_)) => Err(BrainError::NoLanguageModel),
            Err(e) => Err(BrainError::Failed(e.to_string())),
        }
    }

    fn suggest(&mut self, req: &SuggestRequest, cancel: &AtomicBool) -> Result<Answer, BrainError> {
        let failed = |e: serde_json::Error| BrainError::Failed(e.to_string());
        let mut wire = serde_json::to_value(req).map_err(failed)?;
        if let Some(o) = wire.as_object_mut() {
            o.remove("words"); // (the protocol's is a yes or no; the engine's holds the settings)
        }
        let mut request: grayling::Request = serde_json::from_value(wire).map_err(failed)?;
        if self.words && req.words != Some(false) {
            request.words = Some(grayling::words::WordsOptions::default());
        }
        let stop = || cancel.load(Ordering::Relaxed);
        match self.engine.suggest(&request, Some(&stop)) {
            Ok(a) => serde_json::from_value(serde_json::to_value(a).map_err(failed)?).map_err(failed),
            Err(Error::Cancelled) => Err(BrainError::Cancelled),
            Err(e) => Err(BrainError::Failed(e.to_string())),
        }
    }

    fn session(&mut self, session: &str, texts: &[String], own: Option<&[bool]>) {
        self.engine.session(session, texts, own);
    }

    fn unload(&mut self) {
        self.engine = Engine::new();
        self.words = false;
        give_back_memory();
    }
}

/// The memory the models were in goes back to the system (glibc keeps freed memory of a thread's arena otherwise, and macOS's malloc keeps
/// the pages of its zones: an idle host would hold on to what the models had).
#[allow(unsafe_code)]
fn give_back_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only asks the allocator to return free pages; it touches no memory of the program's.
    unsafe {
        libc::malloc_trim(0);
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            // <malloc/malloc.h>: a null zone is every zone; a goal of 0 asks for all that can be given back. Returns the bytes released.
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // SAFETY: the system's own call, with the null zone it documents (all zones) and no pointer of ours; it only returns free pages.
        unsafe {
            malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        }
    }
}
