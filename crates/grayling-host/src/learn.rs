//! Learning behind the host's `Learn` seam: an adapter from `grayling-learn` (which depends on no host) to `seams::Learn` and
//! `LearnHooks`, with what the host holds put behind the learner's own traits: the settings and the day word suggestions were
//! first used (the `Store`), the small model's release (the `Setup`), the memory (the `MemoryProbe`), and the programs the host keeps
//! the process ids of (the `Procs`).
//!
//! How it is joined in (see the report of the change that added this file):
//!
//! ```ignore
//! let adapter = LearnAdapter::new(LearnOptions { data, store: store.clone(), setup: setup.clone(), memory: memory.clone(),
//!                                                pythons: Arc::new(EnvPythons) /* or the fetch crate's */ });
//! Parts { learn: adapter.clone(), .. }
//! // once the service exists (it makes the `Procs`):
//! adapter.attach_procs(service.procs().clone());
//! // and on each request for a suggestion: adapter.request_clock().store(now_ms, Ordering::SeqCst);
//! ```

use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, OnceLock};

use grayling_learn::{Cancel, Config, Hooks, Learner, Provider, Pythons, Release, Settings as LearnSettings};
use grayling_protocol::messages::*;

use crate::memory::MemoryProbe;
use crate::procs::{Kind, Procs};
use crate::seams::*;

/// What the adapter is made of.
pub struct LearnOptions {
    /// The data folder (`personal/`, `learn.json` and `learn/` go under it).
    pub data: PathBuf,
    pub store: Arc<dyn Store>,
    pub setup: Arc<dyn Setup>,
    pub memory: Arc<dyn MemoryProbe>,
    /// The Python environments (the fetch crate's); `EnvPythons` until they land.
    pub pythons: Arc<dyn Pythons>,
}

/// The settings of the host as learning reads them.
pub fn learn_settings(s: &Settings) -> LearnSettings {
    LearnSettings {
        personalise: s.personalise,
        schedule: s.schedule,
        user_weight: s.user_weight,
        train_threads: s.train_threads,
        train_gpu: s.train_gpu,
    }
}

struct AdapterHooks {
    host: Mutex<Option<Arc<dyn LearnHooks>>>,
    procs: OnceLock<Arc<Procs>>,
    store: Arc<dyn Store>,
    setup: Arc<dyn Setup>,
    memory: Arc<dyn MemoryProbe>,
}

impl AdapterHooks {
    fn host(&self) -> Option<Arc<dyn LearnHooks>> {
        self.host.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Hooks for AdapterHooks {
    fn settings(&self) -> LearnSettings {
        learn_settings(&self.store.settings())
    }
    fn used_at(&self) -> Option<u64> {
        self.store.used_at()
    }
    fn release(&self) -> Result<Release, String> {
        let p = self.setup.ready().map_err(|e| e.0)?;
        Ok(Release { dir: p.model_dir, base: p.base })
    }
    fn memory_available(&self) -> Option<u64> {
        self.memory.available()
    }
    fn last_request_at(&self) -> u64 {
        // The host's own clock of requests is `LearnAdapter::request_clock`, which the learner reads itself.
        0
    }
    fn send_texts(&self, conn: u64, event: TextsEvent) -> bool {
        self.host().is_some_and(|h| h.send_texts(conn, event))
    }
    fn changed(&self) {
        if let Some(h) = self.host() {
            h.changed();
        }
    }
    fn unload_models(&self) {
        if let Some(h) = self.host() {
            h.unload_models();
        }
    }
    fn personal_changed(&self) {
        if let Some(h) = self.host() {
            h.personal_changed();
        }
    }
    fn track_train(&self, pid: u32, marker: &str) {
        if let Some(p) = self.procs.get() {
            p.track(Kind::Train, pid, marker);
        }
    }
    fn untrack_train(&self, pid: u32) {
        if let Some(p) = self.procs.get() {
            p.untrack(pid);
        }
    }
    fn leftover_training(&self) -> bool {
        self.procs.get().is_some_and(|p| p.leftover_training())
    }
}

pub struct LearnAdapter {
    learner: Learner,
    hooks: Arc<AdapterHooks>,
}

impl LearnAdapter {
    pub fn new(o: LearnOptions) -> Arc<LearnAdapter> {
        LearnAdapter::with_config(Config::here(o.data.clone()), o)
    }

    /// With a configuration of one's own (a test's clock and timings).
    pub fn with_config(cfg: Config, o: LearnOptions) -> Arc<LearnAdapter> {
        let hooks =
            Arc::new(AdapterHooks { host: Mutex::new(None), procs: OnceLock::new(), store: o.store, setup: o.setup, memory: o.memory });
        let learner = Learner::new(cfg, hooks.clone(), o.pythons);
        Arc::new(LearnAdapter { learner, hooks })
    }

    /// The host's `Procs` (the service makes them): the learning run's process id is kept there, so that a host killed with -9 does
    /// not leave it unnoticed, and so that a new host waits for it to save its place.
    pub fn attach_procs(&self, procs: Arc<Procs>) {
        let _ = self.hooks.procs.set(procs);
    }

    /// The host bumps this (ms since 1970) when it answers a request for a suggestion: learning waits for the person to be quiet.
    pub fn request_clock(&self) -> Arc<AtomicU64> {
        self.learner.request_clock()
    }

    pub fn learner(&self) -> &Learner {
        &self.learner
    }
}

fn provider(who: &Who) -> Provider {
    Provider::new(&who.client, &who.instance)
}

impl Learn for LearnAdapter {
    fn bind(&self, hooks: Arc<dyn LearnHooks>) {
        *self.hooks.host.lock().unwrap_or_else(|e| e.into_inner()) = Some(hooks);
        self.learner.start();
    }
    fn training(&self) -> TrainingStatus {
        self.learner.training()
    }
    fn active(&self) -> bool {
        self.learner.active()
    }
    fn learn(&self, action: LearnAction) -> Result<(), String> {
        self.learner.learn(action)
    }
    fn provide(&self, conn: u64, who: &Who, p: Provide) {
        self.learner.provide(conn, provider(who), p);
    }
    fn texts(&self, conn: u64, reply: TextsReply) {
        self.learner.texts(conn, reply);
    }
    fn disconnected(&self, conn: u64) {
        self.learner.disconnected(conn);
    }
    fn settings_changed(&self, old: &Settings, new: &Settings) {
        self.learner.settings_changed(&learn_settings(old), &learn_settings(new));
    }
    fn stop(&self) {
        self.learner.stop();
    }
    fn requested(&self) {
        self.learner.request_clock().store(now_ms(), std::sync::atomic::Ordering::SeqCst);
    }
    fn attach_procs(&self, procs: Arc<Procs>) {
        LearnAdapter::attach_procs(self, procs);
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Python for learning from the environment until set-up lands: `GRAYLING_PYTHON` (a Python with PyTorch, tokenizers, NumPy and
/// safetensors) for both the processor and the graphics card; nothing is installed.
pub struct EnvPythons;

impl EnvPythons {
    fn python() -> PathBuf {
        std::env::var_os("GRAYLING_PYTHON").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_default()
    }
}

impl Pythons for EnvPythons {
    fn cpu_ready(&self) -> bool {
        EnvPythons::python().is_file()
    }
    fn prepare_cpu(&self, _report: &dyn Fn(String), _cancel: &Cancel) -> Result<(), String> {
        Err("set-up of Python for learning is not available yet (set GRAYLING_PYTHON)".into())
    }
    fn gpu_ready(&self, _tag: &str) -> bool {
        EnvPythons::python().is_file()
    }
    fn prepare_gpu(&self, _tag: &str, _report: &dyn Fn(String), _cancel: &Cancel) -> Result<(), String> {
        Err("set-up of Python for learning is not available yet (set GRAYLING_PYTHON)".into())
    }
    fn cpu_python(&self) -> PathBuf {
        EnvPythons::python()
    }
    fn gpu_python(&self) -> PathBuf {
        EnvPythons::python()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::standins::MemoryStore;
    use crate::testing::{FakeMemory, FakeSetup};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn hooks(procs: Option<Arc<Procs>>) -> AdapterHooks {
        let h = AdapterHooks {
            host: Mutex::new(None),
            procs: OnceLock::new(),
            store: Arc::new(MemoryStore::new()),
            setup: FakeSetup::new(true),
            memory: FakeMemory::new(5000, 16000),
        };
        if let Some(p) = procs {
            let _ = h.procs.set(p);
        }
        h
    }

    #[test]
    fn the_hooks_read_what_the_host_holds() {
        let h = hooks(None);
        let s = h.settings();
        assert!(s.personalise && s.train_gpu && s.user_weight == 4 && s.schedule == Schedule::Nightly);
        assert_eq!(h.used_at(), None);
        h.store.mark_used(42);
        assert_eq!(h.used_at(), Some(42));
        assert_eq!(h.memory_available(), Some(5000 * 1024 * 1024));
        let r = h.release().unwrap();
        assert_eq!(r.dir, std::env::temp_dir());
        assert_eq!(r.base, format!("dir:{}", std::env::temp_dir().display()));
        // Not set up: the reason comes through.
        let fs = FakeSetup::new(false);
        let h2 = AdapterHooks { setup: fs, ..hooks(None) };
        assert_eq!(h2.release().unwrap_err(), "the small model is not set up");
        // Nobody is bound yet: nothing is sent.
        assert!(!h.send_texts(1, TextsEvent { reference: "a".into(), file: "f".into(), since: 0, until: 1, fresh_since: 0 }));
        assert!(!h.leftover_training());
    }

    #[test]
    fn a_run_is_kept_in_the_hosts_procs_and_a_leftover_one_is_waited_for() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("pids.json");
        let procs = Arc::new(Procs::new(&file));
        let h = hooks(Some(procs.clone()));
        h.track_train(4242, "/x/train.py");
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(
            (v[0]["pid"].as_u64(), v[0]["kind"].as_str(), v[0]["marker"].as_str()),
            (Some(4242), Some("train"), Some("/x/train.py"))
        );
        h.untrack_train(4242);
        assert!(!file.exists());
        // An earlier host's run: told to stop, and given its time to save; a new run waits for it.
        let mut left = Command::new("sh")
            .args(["-c", "trap 'sleep 1; exit 0' TERM; while true; do sleep 0.05; done", "marker-a-leftover-train"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        std::fs::write(&file, serde_json::json!([{"pid": left.id(), "kind": "train", "marker": "marker-a-leftover-train"}]).to_string())
            .unwrap();
        assert_eq!(procs.reap_leftovers(Duration::from_secs(1), Duration::from_secs(10)), 1);
        assert!(h.leftover_training(), "still saving: a new run waits");
        let end = Instant::now() + Duration::from_secs(10);
        // (It is this test's child: it must be reaped to be gone for `alive`.)
        while h.leftover_training() && Instant::now() < end {
            let _ = left.try_wait();
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = left.kill();
        let _ = left.wait();
        assert!(!h.leftover_training());
    }
}
