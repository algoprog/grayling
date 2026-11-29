//! The real brain: `grayling::Engine` behind the `Brain` trait. Built only with the cargo feature `engine`.
//!
//! NOT COMPILED YET: `grayling::Engine` is a stub while the engine is being written, so this file follows the signatures of
//! docs/engine.md ("engine.rs") and has never been through a compiler. When `Engine` lands, build with
//! `cargo build -p grayling-host --features engine` and fix what the compiler says; nothing else in the host changes.
//!
//! The requests and answers are converted through JSON: the protocol's `SuggestRequest` and `Answer` have the same field names as
//! the engine's `Request` and `Answer` (crates/grayling/src/api.rs), by design, and fields one side does not know are ignored (the
//! protocol's `Answer` keeps them in `extra`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use grayling::llm::{LargeModel, LlamaClient};
use grayling::{Engine, Error, LoadOptions};
use grayling_protocol::messages::{Answer, SuggestRequest};

use crate::worker::{Brain, BrainError, BrainLoaded, LoadSpec};

/// How many of the language model's likeliest tokens are asked for, and how long it may take to answer a prompt.
const LLM_TOP_K: usize = 1000;
const LLM_TIMEOUT: Duration = Duration::from_secs(5);

pub struct RealBrain {
    engine: Engine,
}

impl RealBrain {
    pub fn new() -> RealBrain {
        RealBrain { engine: Engine::new() }
    }
}

impl Default for RealBrain {
    fn default() -> Self {
        RealBrain::new()
    }
}

/// A client of llama-server at `url` (None when it cannot be made: the engine goes on without the language model).
fn llm(url: Option<&str>) -> Option<Box<dyn LargeModel>> {
    let c = LlamaClient::new(url?, LLM_TOP_K, LLM_TIMEOUT).ok()?;
    Some(Box::new(c))
}

impl Brain for RealBrain {
    fn load(&mut self, spec: &LoadSpec) -> Result<BrainLoaded, String> {
        let options = LoadOptions { fix: true, threads: spec.threads, ..LoadOptions::default() };
        let loaded = self
            .engine
            .load(&spec.model_dir, spec.personal_dir.as_deref(), llm(spec.llm_url.as_deref()), &options, spec.calibration.as_ref(), None)
            .map_err(|e| e.to_string())?;
        Ok(BrainLoaded { model: loaded.model, languages: loaded.languages, personal_error: loaded.personal_error })
    }

    fn set_llm(&mut self, url: Option<&str>) {
        self.engine.set_llm(llm(url));
    }

    fn suggest(&mut self, req: &SuggestRequest, cancel: &AtomicBool) -> Result<Answer, BrainError> {
        let request: grayling::Request = serde_json::from_value(serde_json::to_value(req).map_err(|e| BrainError::Failed(e.to_string()))?)
            .map_err(|e| BrainError::Failed(e.to_string()))?;
        let stop = || cancel.load(Ordering::Relaxed);
        match self.engine.suggest(&request, Some(&stop)) {
            Ok(a) => serde_json::from_value(serde_json::to_value(a).map_err(|e| BrainError::Failed(e.to_string()))?)
                .map_err(|e| BrainError::Failed(e.to_string())),
            Err(Error::Cancelled) => Err(BrainError::Cancelled),
            Err(e) => Err(BrainError::Failed(e.to_string())),
        }
    }

    fn session(&mut self, session: &str, texts: &[String], own: Option<&[bool]>) {
        self.engine.session(session, texts, own);
    }

    fn unload(&mut self) {
        self.engine = Engine::new();
    }
}
