//! Stand-ins for tests: a fake brain with scripted delays, a fake set-up and a fake learning part, and a host run on a thread
//! of its own. Not used by the `grayling` program.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use grayling_protocol::messages::*;
use grayling_protocol::paths::Paths;

use crate::host::{Host, HostOptions, StartError};
use crate::memory::MemoryProbe;
use crate::seams::*;
use crate::service::{End, Service, Timings};
use crate::standins::{MemoryStore, NoAdopt};
use crate::worker::{Brain, BrainError, BrainLoaded, LoadSpec};

// ---- the brain ------------------------------------------------------------------------------------------------------------

type DelayFn = dyn Fn(&str) -> Duration + Send + Sync;

/// What a fake brain does, and what it was asked (`log`: `load`, `set_llm:<url or ->`, `suggest:<text>`, `done:<text>`,
/// `cancelled:<text>`, `session:<name>:<n>`, `unload`).
pub struct FakeScript {
    log: Mutex<Vec<String>>,
    pub load_ms: AtomicU64,
    pub fail_load: AtomicBool,
    pub delay: Mutex<Box<DelayFn>>,
    /// A request with this text makes the brain panic.
    pub panic_on: Mutex<Option<String>>,
    pub loads: AtomicU64,
    /// The theta of the last request, as it reached the brain.
    pub last_theta: Mutex<Option<BTreeMap<String, f64>>>,
    pub last_session: Mutex<Option<String>>,
    /// A fix to answer with.
    pub fix: Mutex<Option<FixAnswer>>,
    /// `correct` answers `no language model` when false.
    pub correct_llm: AtomicBool,
}

impl FakeScript {
    pub fn new() -> Arc<FakeScript> {
        Arc::new(FakeScript {
            log: Mutex::new(Vec::new()),
            load_ms: AtomicU64::new(0),
            fail_load: AtomicBool::new(false),
            delay: Mutex::new(Box::new(|_| Duration::from_millis(5))),
            panic_on: Mutex::new(None),
            loads: AtomicU64::new(0),
            last_theta: Mutex::new(None),
            last_session: Mutex::new(None),
            fix: Mutex::new(None),
            correct_llm: AtomicBool::new(true),
        })
    }

    pub fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn push(&self, s: String) {
        self.log.lock().unwrap().push(s);
    }

    pub fn set_delay(&self, f: impl Fn(&str) -> Duration + Send + Sync + 'static) {
        *self.delay.lock().unwrap() = Box::new(f);
    }

    /// Waits until the log has an entry that starts with `prefix`; the entry.
    pub fn wait_for(&self, prefix: &str, within: Duration) -> Option<String> {
        let end = Instant::now() + within;
        loop {
            if let Some(e) = self.log().into_iter().find(|e| e.starts_with(prefix)) {
                return Some(e);
            }
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn count(&self, prefix: &str) -> usize {
        self.log().iter().filter(|e| e.starts_with(prefix)).count()
    }
}

pub struct FakeBrain(pub Arc<FakeScript>);

/// The answer a fake brain gives to `text`.
pub fn answer_for(text: &str) -> Answer {
    Answer {
        word: format!("ans:{text}"),
        next: String::new(),
        conf: 0.9,
        conf_next: 0.0,
        theta: 0.3,
        show: true,
        show_next: false,
        plan: Plan::Slm,
        lang: None,
        model: Some("base".into()),
        fix: None,
        rows: 1,
        ms: Millis::default(),
        extra: Default::default(),
    }
}

impl Brain for FakeBrain {
    fn load(&mut self, _spec: &LoadSpec) -> Result<BrainLoaded, String> {
        let s = &self.0;
        s.push("load".into());
        s.loads.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(s.load_ms.load(Ordering::SeqCst)));
        if s.fail_load.load(Ordering::SeqCst) {
            return Err("the models are broken".into());
        }
        Ok(BrainLoaded { model: "base".into(), languages: BTreeMap::new(), personal_error: None })
    }

    fn set_llm(&mut self, url: Option<&str>) {
        self.0.push(format!("set_llm:{}", url.unwrap_or("-")));
    }

    fn suggest(&mut self, req: &SuggestRequest, cancel: &AtomicBool) -> Result<Answer, BrainError> {
        let s = &self.0;
        s.push(format!("suggest:{}", req.text));
        *s.last_theta.lock().unwrap() = req.theta.clone();
        *s.last_session.lock().unwrap() = req.session.clone();
        if s.panic_on.lock().unwrap().as_deref() == Some(req.text.as_str()) {
            panic!("a scripted panic");
        }
        let total = (s.delay.lock().unwrap())(&req.text);
        let end = Instant::now() + total;
        while Instant::now() < end {
            if cancel.load(Ordering::SeqCst) {
                s.push(format!("cancelled:{}", req.text));
                return Err(BrainError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        s.push(format!("done:{}", req.text));
        let mut a = answer_for(&req.text);
        a.fix = s.fix.lock().unwrap().clone();
        Ok(a)
    }

    fn correct(&mut self, req: &CorrectRequest, cancel: &AtomicBool) -> Result<Correction, BrainError> {
        let s = &self.0;
        s.push(format!("correct:{}", req.text));
        if !s.correct_llm.load(Ordering::SeqCst) {
            return Err(BrainError::NoLanguageModel);
        }
        let total = (s.delay.lock().unwrap())(&req.text);
        let end = Instant::now() + total;
        while Instant::now() < end {
            if cancel.load(Ordering::SeqCst) {
                s.push(format!("correct-cancelled:{}", req.text));
                return Err(BrainError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        s.push(format!("correct-done:{}", req.text));
        Ok(crate::fake::correct_for(req))
    }

    fn set_llm_adapter(&mut self, url: Option<&str>, adapter: bool) {
        self.0.push(format!("set_llm:{}{}", url.unwrap_or("-"), if adapter { " +adapter" } else { "" }));
    }

    fn session(&mut self, session: &str, texts: &[String], _own: Option<&[bool]>) {
        self.0.push(format!("session:{session}:{}", texts.len()));
    }

    fn unload(&mut self) {
        self.0.push("unload".into());
    }
}

// ---- set-up -----------------------------------------------------------------------------------------------------------------

/// A set-up that is ready (or not, until `prepare` has run).
pub struct FakeSetup {
    pub ready: Arc<AtomicBool>,
    pub dir: PathBuf,
    pub prepare_ms: AtomicU64,
    pub prepare_error: Mutex<Option<String>>,
    pub prepares: AtomicU64,
    pub llm: Mutex<Option<LlmFiles>>,
    pub llm_prepares: AtomicU64,
    /// The download address of the settings the set-up was last told.
    pub mirror: Mutex<String>,
    pub personal: Mutex<Option<Personal>>,
    /// What `prepare` is downloading now, in bytes (set while it runs).
    pub bytes: Arc<Mutex<Option<(grayling_protocol::messages::SetupWhat, u64, u64)>>>,
    /// The word list the set-up has (a `Prepare::Words` brings it), whether it is published, and how often it was asked for.
    pub words: Arc<Mutex<Option<PathBuf>>>,
    pub words_published: AtomicBool,
    pub words_prepares: AtomicU64,
    /// How many times the sentence-correction files were asked for.
    pub correct_prepares: AtomicU64,
    /// The sentence-correction files the set-up has, and the ones a `Prepare::Correct` brings (published, not downloaded yet).
    pub correct: Arc<Mutex<Option<crate::seams::CorrectFiles>>>,
    pub correct_pending: Arc<Mutex<Option<crate::seams::CorrectFiles>>>,
}

impl FakeSetup {
    pub fn new(ready: bool) -> Arc<FakeSetup> {
        Arc::new(FakeSetup {
            ready: Arc::new(AtomicBool::new(ready)),
            dir: std::env::temp_dir(),
            prepare_ms: AtomicU64::new(0),
            prepare_error: Mutex::new(None),
            prepares: AtomicU64::new(0),
            llm: Mutex::new(None),
            llm_prepares: AtomicU64::new(0),
            mirror: Mutex::new(String::new()),
            personal: Mutex::new(None),
            bytes: Arc::default(),
            words: Arc::default(),
            words_published: AtomicBool::new(false),
            words_prepares: AtomicU64::new(0),
            correct_prepares: AtomicU64::new(0),
            correct: Arc::default(),
            correct_pending: Arc::default(),
        })
    }
}

impl Setup for FakeSetup {
    fn ready(&self) -> Result<SetupPaths, Why> {
        if self.ready.load(Ordering::SeqCst) {
            Ok(SetupPaths {
                personal: self.personal.lock().unwrap().clone(),
                words: self.words.lock().unwrap().clone(),
                ..SetupPaths::new(self.dir.clone())
            })
        } else {
            Err(Why("the small model is not set up".into()))
        }
    }

    fn downloading(&self) -> Option<(grayling_protocol::messages::SetupWhat, u64, u64)> {
        *self.bytes.lock().unwrap()
    }

    fn words_missing(&self) -> bool {
        self.words_published.load(Ordering::SeqCst) && self.words.lock().unwrap().is_none()
    }

    fn correct_files(&self) -> Option<crate::seams::CorrectFiles> {
        self.correct.lock().unwrap().clone()
    }

    fn correct_missing(&self) -> bool {
        self.correct_pending.lock().unwrap().is_some()
    }

    fn llm_files(&self, _quant: Quant) -> Option<LlmFiles> {
        self.llm.lock().unwrap().clone()
    }

    fn set_mirror(&self, mirror: &str) {
        *self.mirror.lock().unwrap() = mirror.to_string();
    }

    fn prepare(&self, what: Prepare, progress: Progress) -> BoxFuture<Result<(), String>> {
        let ms = self.prepare_ms.load(Ordering::SeqCst);
        let err = self.prepare_error.lock().unwrap().clone();
        match what {
            Prepare::Small => self.prepares.fetch_add(1, Ordering::SeqCst),
            Prepare::Llm(_) => self.llm_prepares.fetch_add(1, Ordering::SeqCst),
            Prepare::Words => self.words_prepares.fetch_add(1, Ordering::SeqCst),
            Prepare::Correct => self.correct_prepares.fetch_add(1, Ordering::SeqCst),
        };
        let ready = self.ready.clone();
        let words_file = self.dir.join("words.bin");
        let words = self.words.clone();
        let bytes = self.bytes.clone();
        let (correct, pending) = (self.correct.clone(), self.correct_pending.clone());
        let which = match what {
            Prepare::Small | Prepare::Words => grayling_protocol::messages::SetupWhat::Small,
            Prepare::Correct => grayling_protocol::messages::SetupWhat::Llm,
            Prepare::Llm(_) => grayling_protocol::messages::SetupWhat::Llm,
        };
        Box::pin(async move {
            *bytes.lock().unwrap() = Some((which, 0, 300_000_000));
            progress("Downloading 0%".into());
            tokio::time::sleep(Duration::from_millis(ms)).await;
            *bytes.lock().unwrap() = Some((which, 300_000_000, 300_000_000));
            progress("Downloading 100%".into());
            *bytes.lock().unwrap() = None;
            match err {
                Some(e) => Err(e),
                None => {
                    // What `Small` fetched is there from now on.
                    if what == Prepare::Small {
                        ready.store(true, Ordering::SeqCst);
                    }
                    if what == Prepare::Words {
                        *words.lock().unwrap() = Some(words_file);
                    }
                    if what == Prepare::Correct {
                        *correct.lock().unwrap() = pending.lock().unwrap().take();
                    }
                    Ok(())
                }
            }
        })
    }
}

/// Memory as a test says.
pub struct FakeMemory {
    pub available_mb: AtomicU64,
    pub total_mb: AtomicU64,
}

impl FakeMemory {
    pub fn new(available_mb: u64, total_mb: u64) -> Arc<FakeMemory> {
        Arc::new(FakeMemory { available_mb: AtomicU64::new(available_mb), total_mb: AtomicU64::new(total_mb) })
    }
}

impl MemoryProbe for FakeMemory {
    fn available(&self) -> Option<u64> {
        Some(self.available_mb.load(Ordering::SeqCst) * 1024 * 1024)
    }
    fn total(&self) -> Option<u64> {
        Some(self.total_mb.load(Ordering::SeqCst) * 1024 * 1024)
    }
}

// ---- learning ---------------------------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct FakeLearn {
    pub active: AtomicBool,
    pub calls: Mutex<Vec<String>>,
    pub hooks: Mutex<Option<Arc<dyn LearnHooks>>>,
}

impl Learn for FakeLearn {
    fn bind(&self, hooks: Arc<dyn LearnHooks>) {
        *self.hooks.lock().unwrap() = Some(hooks);
    }
    fn training(&self) -> TrainingStatus {
        TrainingStatus::idle()
    }
    fn active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }
    fn learn(&self, action: LearnAction) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("learn:{action:?}"));
        Ok(())
    }
    fn provide(&self, conn: u64, who: &Who, p: Provide) {
        self.calls.lock().unwrap().push(format!("provide:{conn}:{}:{}", who.client, p.on));
    }
    fn texts(&self, conn: u64, reply: TextsReply) {
        self.calls.lock().unwrap().push(format!("texts:{conn}:{}", reply.reference));
    }
    fn disconnected(&self, conn: u64) {
        self.calls.lock().unwrap().push(format!("disconnected:{conn}"));
    }
    fn stop(&self) {
        self.calls.lock().unwrap().push("stop".into());
    }
}

// ---- a host on a thread --------------------------------------------------------------------------------------------------------

/// What a test holds of the parts it gave the host.
pub struct Fakes {
    pub script: Arc<FakeScript>,
    pub setup: Arc<FakeSetup>,
    pub memory: Arc<FakeMemory>,
    pub learn: Arc<FakeLearn>,
    pub store: Arc<MemoryStore>,
}

impl Fakes {
    /// Fakes that are ready: set up, 16 GB with 12 free.
    pub fn new() -> Fakes {
        Fakes {
            script: FakeScript::new(),
            setup: FakeSetup::new(true),
            memory: FakeMemory::new(12_000, 16_000),
            learn: Arc::new(FakeLearn::default()),
            store: Arc::new(MemoryStore::new()),
        }
    }

    pub fn parts(&self) -> Parts {
        let script = self.script.clone();
        Parts {
            brain: Box::new(move || Box::new(FakeBrain(script))),
            setup: self.setup.clone(),
            store: self.store.clone(),
            learn: self.learn.clone(),
            adopt: Arc::new(NoAdopt),
            memory: self.memory.clone(),
        }
    }
}

impl Default for Fakes {
    fn default() -> Self {
        Fakes::new()
    }
}

/// A host running in this process, on a thread of its own.
pub struct TestHost {
    pub paths: Paths,
    pub service: Arc<Service>,
    thread: Option<JoinHandle<End>>,
}

impl TestHost {
    pub fn start(home: &Path, version: &str, timings: Timings, parts: Parts) -> Result<TestHost, String> {
        TestHost::start_off(home, version, timings, parts, false)
    }

    /// `off`: as with `GRAYLING=off`.
    pub fn start_off(home: &Path, version: &str, timings: Timings, parts: Parts, off: bool) -> Result<TestHost, String> {
        let paths = Paths::for_home(home).map_err(|e| e.to_string())?;
        let (tx, rx) = std::sync::mpsc::channel();
        let (p2, v) = (paths.clone(), version.to_string());
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(async move {
                match Host::start(HostOptions { paths: p2, version: v, off, timings, parts }).await {
                    Ok(host) => {
                        let _ = tx.send(Ok(host.service.clone()));
                        host.run().await
                    }
                    Err(e) => {
                        let _ = tx.send(Err(match e {
                            StartError::Busy => "busy".to_string(),
                            StartError::Io(e) => e.to_string(),
                        }));
                        End::Signal
                    }
                }
            })
        });
        let service = rx.recv_timeout(Duration::from_secs(10)).map_err(|e| e.to_string())??;
        Ok(TestHost { paths, service, thread: Some(thread) })
    }

    /// Ends it as a signal would, and waits for the end.
    pub fn stop(&mut self) -> Option<End> {
        self.service.begin_end(End::Signal);
        self.thread.take().and_then(|t| t.join().ok())
    }

    /// Waits for it to end by itself.
    pub fn wait(&mut self, within: Duration) -> Option<End> {
        let end = Instant::now() + within;
        let t = self.thread.as_ref()?;
        while !t.is_finished() {
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.thread.take().and_then(|t| t.join().ok())
    }
}

impl Drop for TestHost {
    fn drop(&mut self) {
        if self.thread.is_some() {
            self.stop();
        }
    }
}
