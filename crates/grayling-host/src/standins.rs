//! Stand-ins for the parts that are written apart: each does what it can without them and says "not available yet" where it
//! cannot. `Parts::standard()` is what the `grayling` program runs on until the real ones land.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use grayling_protocol::messages::*;

use crate::memory::System;
use crate::seams::*;
use crate::worker::{Brain, BrainError, BrainLoaded, LoadSpec};

// ---- the brain that is not there -------------------------------------------------------------------------------------------

/// The brain of a program built without the engine (the cargo feature `engine`): loading says so.
pub struct NoBrain;

impl Brain for NoBrain {
    fn load(&mut self, _: &LoadSpec) -> Result<BrainLoaded, String> {
        Err("this program was built without the engine (cargo feature `engine`)".into())
    }
    fn set_llm(&mut self, _: Option<&str>) {}
    fn suggest(&mut self, _: &SuggestRequest, _: &std::sync::atomic::AtomicBool) -> Result<Answer, BrainError> {
        Err(BrainError::Failed("no engine".into()))
    }
    fn session(&mut self, _: &str, _: &[String], _: Option<&[bool]>) {}
    fn unload(&mut self) {}
}

// ---- set-up from the environment ---------------------------------------------------------------------------------------------

/// Until set-up exists: the small model's folder from `GRAYLING_MODEL_DIR`, the language model's file from `GRAYLING_GGUF`,
/// llama.cpp's server from `GRAYLING_LLAMA_SERVER`. Nothing is downloaded.
pub struct EnvSetup;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

impl Setup for EnvSetup {
    fn ready(&self) -> Result<SetupPaths, Why> {
        match env_path("GRAYLING_MODEL_DIR") {
            Some(d) if d.is_dir() => Ok(SetupPaths { model_dir: d, calibration: None, personal: None }),
            Some(d) => Err(Why(format!("GRAYLING_MODEL_DIR ({}) is not a folder", d.display()))),
            None => Err(Why("the small model is not set up (set-up is not available yet: set GRAYLING_MODEL_DIR)".into())),
        }
    }

    fn llm_files(&self, _quant: Quant) -> Option<LlmFiles> {
        let binary = env_path("GRAYLING_LLAMA_SERVER").filter(|p| p.is_file())?;
        let gguf = env_path("GRAYLING_GGUF").filter(|p| p.is_file())?;
        Some(LlmFiles { binary, gguf })
    }

    fn prepare(&self, _what: Prepare, _progress: Progress) -> BoxFuture<Result<(), String>> {
        Box::pin(async { Err("set-up is not available yet (set GRAYLING_MODEL_DIR, GRAYLING_GGUF, GRAYLING_LLAMA_SERVER)".to_string()) })
    }
}

// ---- stores in memory ---------------------------------------------------------------------------------------------------------

/// Settings, counts and kept words that live as long as the host (nothing is written).
#[derive(Default)]
pub struct MemoryStore {
    inner: Mutex<MemInner>,
}

#[derive(Default)]
struct MemInner {
    settings: Settings,
    used: Option<u64>,
    usage: BTreeMap<Who, (u64, Counts)>,
    kept: VecDeque<String>,
}

/// The most words kept as typed (the oldest go).
pub const KEPT_MAX: usize = 500;

impl MemoryStore {
    pub fn new() -> MemoryStore {
        MemoryStore::default()
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

impl Store for MemoryStore {
    fn settings(&self) -> Settings {
        self.inner.lock().unwrap().settings.clone()
    }
    fn save_settings(&self, s: &Settings) -> Result<(), String> {
        self.inner.lock().unwrap().settings = s.clone();
        Ok(())
    }
    fn used_at(&self) -> Option<u64> {
        self.inner.lock().unwrap().used
    }
    fn mark_used(&self, at: u64) {
        self.inner.lock().unwrap().used.get_or_insert(at);
    }
    fn add_usage(&self, who: &Who, report: &UsageReport) -> (Usage, Thresholds) {
        {
            let mut g = self.inner.lock().unwrap();
            g.usage.entry(who.clone()).or_insert_with(|| (now_ms(), Counts::default())).1.add(&report.counts);
        }
        self.usage(who)
    }
    fn usage(&self, who: &Who) -> (Usage, Thresholds) {
        let g = self.inner.lock().unwrap();
        let (since, total) = g.usage.get(who).copied().unwrap_or((now_ms(), Counts::default()));
        // (No days are kept here: today and the week are the total.)
        (Usage { since, total, today: total, week: total }, Thresholds { judged: 0, needed: 400, fitted: false })
    }
    fn reset_usage(&self, who: &Who) {
        self.inner.lock().unwrap().usage.remove(who);
    }
    fn theta(&self, _who: &Who, _precision: f64) -> Option<BTreeMap<String, f64>> {
        None
    }
    fn keep(&self, word: &str) -> u64 {
        let mut g = self.inner.lock().unwrap();
        let w = word.to_lowercase();
        g.kept.retain(|x| *x != w);
        g.kept.push_back(w);
        while g.kept.len() > KEPT_MAX {
            g.kept.pop_front();
        }
        g.kept.len() as u64
    }
    fn is_kept(&self, word: &str) -> bool {
        let w = word.to_lowercase();
        self.inner.lock().unwrap().kept.contains(&w)
    }
    fn kept_count(&self) -> u64 {
        self.inner.lock().unwrap().kept.len() as u64
    }
    fn forget_kept(&self) {
        self.inner.lock().unwrap().kept.clear();
    }
}

// ---- learning that is not there ---------------------------------------------------------------------------------------------

/// No learning: every action is refused with the reason.
pub struct NoLearn;

impl Learn for NoLearn {
    fn training(&self) -> TrainingStatus {
        TrainingStatus::idle()
    }
    fn active(&self) -> bool {
        false
    }
    fn learn(&self, _action: LearnAction) -> Result<(), String> {
        Err("learning is not available yet".into())
    }
    fn provide(&self, _: u64, _: &Who, _: Provide) {}
    fn texts(&self, _: u64, _: TextsReply) {}
    fn disconnected(&self, _: u64) {}
}

pub struct NoAdopt;

impl Adopter for NoAdopt {
    fn adopt(&self, _what: &Adopt) -> Result<Vec<String>, String> {
        Err("adopting is not available yet".into())
    }
}

impl Parts {
    /// What the `grayling` program is made of until the other parts land: the engine when built with it, set-up from the
    /// environment, stores in memory, no learning.
    pub fn standard() -> Parts {
        Parts {
            brain: Box::new(|| {
                #[cfg(feature = "engine")]
                {
                    Box::new(crate::real::RealBrain::new())
                }
                #[cfg(not(feature = "engine"))]
                {
                    Box::new(NoBrain)
                }
            }),
            setup: Arc::new(EnvSetup),
            store: Arc::new(MemoryStore::new()),
            learn: Arc::new(NoLearn),
            adopt: Arc::new(NoAdopt),
            memory: Arc::new(System),
        }
    }
}
