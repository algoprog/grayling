//! The host's `Setup` over `grayling-fetch`: where the small model, the language model and llama.cpp are, and fetching what is missing
//! through the child (`grayling fetch`), so that the host itself opens nothing but loopback addresses. And the Python environments learning
//! runs from (`grayling_learn::Pythons`).
//!
//! The personal model is `<data>/personal` (grayling-learn's layout, with its `state.json`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use grayling_fetch::{Cancel, Fetching, Quant as FetchQuant, Setup as Fetcher, SetupError, pins};
use grayling_learn::personal::{Layout, has_personal, personal_state};
use grayling_protocol::messages::{Quant, SetupWhat};

use crate::seams::*;

pub fn quant_of(q: Quant) -> FetchQuant {
    match q {
        Quant::Q8 => FetchQuant::Q8,
        Quant::Q4 => FetchQuant::Q4,
    }
}

/// Stops what it holds when it is dropped (a download that is let go of must not go on).
struct StopOnDrop(Cancel);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// The set-up of the program: files in the data folder and the cache, fetched by the child.
pub struct RealSetup {
    fetcher: Arc<Fetcher>,
}

impl RealSetup {
    pub fn new(fetcher: Arc<Fetcher>) -> RealSetup {
        RealSetup { fetcher }
    }

    pub fn fetcher(&self) -> &Arc<Fetcher> {
        &self.fetcher
    }

    /// The personal model: its folder and what its `state.json` says, when it is whole.
    fn personal(&self) -> Option<Personal> {
        let dir = Layout::new(self.fetcher.data_dir()).personal();
        if !has_personal(&dir) {
            return None;
        }
        let st = personal_state(&dir);
        let mtime = || {
            std::fs::metadata(dir.join("model.safetensors"))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
        };
        Some(Personal {
            trained_at: st.as_ref().map(|s| s.trained_at).filter(|t| *t > 0).or_else(mtime).unwrap_or(1),
            tokens: st.as_ref().and_then(|s| s.tokens),
            languages: st.and_then(|s| s.languages),
            dir,
        })
    }
}

impl Setup for RealSetup {
    fn ready(&self) -> Result<SetupPaths, Why> {
        if let Some(problem) = self.fetcher.problem() {
            return Err(Why(problem));
        }
        let own = self.fetcher.own_release();
        Ok(SetupPaths {
            model_dir: self.fetcher.release_dir(),
            calibration: (!own).then(pins::calibration),
            calibration_marg: (!own).then(pins::calibration_marg),
            personal: self.personal(),
            base: self.fetcher.base_id(),
            words: self.fetcher.words_path(),
        })
    }

    fn set_mirror(&self, mirror: &str) {
        self.fetcher.set_mirror(mirror);
    }

    fn llm_files(&self, quant: Quant) -> Option<LlmFiles> {
        Some(LlmFiles { binary: self.fetcher.llama_binary()?, gguf: self.fetcher.gguf_path(quant_of(quant))? })
    }

    fn prepare(&self, what: Prepare, progress: Progress) -> BoxFuture<Result<(), String>> {
        let f = self.fetcher.clone();
        Box::pin(async move {
            let cancel = Cancel::new();
            let _stop = StopOnDrop(cancel.clone());
            tokio::task::spawn_blocking(move || {
                let say = move |d: &str| progress(d.to_string());
                match what {
                    Prepare::Small => f.prepare_release(say, &cancel),
                    Prepare::Words => f.prepare_words(say, &cancel),
                    Prepare::Correct => f.prepare_correct(say, &cancel),
                    Prepare::Llm(q) => {
                        let (a, b) = (say.clone(), say);
                        f.prepare_llama(a, &cancel).and_then(|()| f.prepare_gguf(quant_of(q), b, &cancel))
                    }
                }
                .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(format!("set-up stopped: {e}")))
        })
    }

    fn words_missing(&self) -> bool {
        self.fetcher.words_missing()
    }

    fn correct_files(&self) -> Option<CorrectFiles> {
        let p = self.fetcher.correct_paths()?;
        Some(CorrectFiles { adapter: p.adapter, gate: p.gate, vocab: p.vocab })
    }

    fn correct_published(&self) -> bool {
        self.fetcher.correct_published()
    }

    fn correct_missing(&self) -> bool {
        self.fetcher.correct_missing()
    }

    fn llm_unsupported(&self) -> Option<String> {
        self.fetcher.llama_unavailable()
    }

    fn download_mb(&self, llm: Option<Quant>) -> Option<u64> {
        Some(self.fetcher.download_bytes(llm.map(quant_of)) >> 20)
    }

    fn downloading(&self) -> Option<(SetupWhat, u64, u64)> {
        let b = self.fetcher.download_bytes_now()?;
        let what = match b.what {
            Fetching::Small => SetupWhat::Small,
            Fetching::Llm => SetupWhat::Llm,
            Fetching::Llama => SetupWhat::Llama,
        };
        Some((what, b.done, b.total))
    }
}

/// The Python environments of learning, made by uv through the child.
pub struct FetchPythons {
    fetcher: Arc<Fetcher>,
}

impl FetchPythons {
    pub fn new(fetcher: Arc<Fetcher>) -> FetchPythons {
        FetchPythons { fetcher }
    }

    /// Runs `work` (which blocks) on a thread of its own, passing on what it reports to `report` from this one, and its cancel from `stop`.
    fn run(
        &self,
        report: &dyn Fn(String),
        stop: &grayling_learn::Cancel,
        work: impl FnOnce(Box<dyn Fn(&str) + Send + Sync>, &Cancel) -> Result<(), SetupError> + Send,
    ) -> Result<(), String> {
        let (tx, rx) = mpsc::channel::<String>();
        let tx = std::sync::Mutex::new(tx);
        let cancel = Cancel::new();
        std::thread::scope(|sc| {
            let c2 = cancel.clone();
            let h = sc.spawn(move || work(Box::new(move |d: &str| drop(tx.lock().unwrap().send(d.to_string()))), &c2));
            loop {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(line) => report(line),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                if stop.is_cancelled() {
                    cancel.cancel();
                }
                if h.is_finished() {
                    while let Ok(line) = rx.try_recv() {
                        report(line);
                    }
                    break;
                }
            }
            h.join().unwrap_or_else(|_| Err(SetupError::failed("set-up stopped unexpectedly")))
        })
        .map_err(|e| e.to_string())
    }
}

impl grayling_learn::Pythons for FetchPythons {
    fn cpu_ready(&self) -> bool {
        self.fetcher.python_ready()
    }

    fn prepare_cpu(&self, report: &dyn Fn(String), cancel: &grayling_learn::Cancel) -> Result<(), String> {
        let f = self.fetcher.clone();
        self.run(report, cancel, move |say, c| f.prepare_python(move |d| say(d), c))
    }

    fn gpu_ready(&self, tag: &str) -> bool {
        self.fetcher.gpu_python_ready(tag)
    }

    fn prepare_gpu(&self, tag: &str, report: &dyn Fn(String), cancel: &grayling_learn::Cancel) -> Result<(), String> {
        let (f, tag) = (self.fetcher.clone(), tag.to_string());
        self.run(report, cancel, move |say, c| f.prepare_gpu_python(&tag, move |d| say(d), c))
    }

    fn cpu_python(&self) -> PathBuf {
        self.fetcher.python_path()
    }

    fn gpu_python(&self) -> PathBuf {
        self.fetcher.gpu_python_path()
    }
}

/// A fetcher for these folders: this program is the child (`grayling fetch`).
pub fn fetcher(data: &Path, cache: &Path) -> Arc<Fetcher> {
    Arc::new(Fetcher::new(data, cache))
}
