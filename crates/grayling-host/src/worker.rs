//! The engine's thread. A `Brain` (the real one wraps `grayling::Engine`; tests use a fake) lives on a std thread of its own,
//! because decoding takes tens of milliseconds of the processor and must not stop the sockets.
//!
//! The queue: one request at a time, in order. The newest request of each tab drops the earlier one, whether it waits or is
//! being decoded (its cancel flag is set, and the brain stops between two steps). A request that waits more than 2 s is dropped
//! (the person has typed on), and a decode that takes more than 10 s is cancelled: a second thread watches the clock. After 10
//! idle minutes the models are unloaded.

use std::collections::{BTreeMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use grayling_protocol::messages::{Answer, CorrectRequest, Correction, SuggestRequest};
use tokio::sync::oneshot;

use crate::seams::Calibration;

/// What the brain is told to load.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadSpec {
    pub model_dir: std::path::PathBuf,
    pub personal_dir: Option<std::path::PathBuf>,
    /// The language model's address, when it runs (it may come later: `set_llm`).
    pub llm_url: Option<String>,
    /// The language model runs with the sentence-correction adapter loaded in it.
    pub llm_adapter: bool,
    pub threads: usize,
    /// The app's thresholds at precisions the release's table does not list.
    pub calibration: Option<Calibration>,
    /// The app's thresholds for the whole-word confidence; none: the confidence is along the decoded tokens (greedy).
    pub calibration_marg: Option<Calibration>,
    /// The word list (a file), when there is one.
    pub words: Option<std::path::PathBuf>,
    /// The sentence-correction gate (`gate.json`) and its word list (`vocab.bin`), when they are there.
    pub correct: Option<(std::path::PathBuf, std::path::PathBuf)>,
}

/// What a load answers (the engine's `Loaded`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BrainLoaded {
    /// `base` or `personal`
    pub model: String,
    pub languages: BTreeMap<String, u64>,
    pub personal_error: Option<String>,
}

#[derive(Debug)]
pub enum BrainError {
    /// The cancel flag was seen.
    Cancelled,
    /// A correction needs the language model with the sentence-correction adapter, and it does not run.
    NoLanguageModel,
    Failed(String),
}

/// The engine, as the host needs it. All calls come from the engine's thread, one at a time.
pub trait Brain: Send + 'static {
    /// Loads the models. Everything is built before anything is swapped in: a load that fails leaves the brain as it was.
    fn load(&mut self, spec: &LoadSpec) -> Result<BrainLoaded, String>;
    /// The language model came up (its address) or went (None).
    fn set_llm(&mut self, url: Option<&str>);
    /// One suggestion. `cancel` is set when it is no longer wanted: stop between two steps with `BrainError::Cancelled`.
    fn suggest(&mut self, req: &SuggestRequest, cancel: &AtomicBool) -> Result<Answer, BrainError>;
    /// One correction (`correct`): the sentence fixed (gated) or improved; no edits when there is nothing to change. `cancel` as for `suggest`.
    /// A brain without the language model's adapter says `BrainError::NoLanguageModel`.
    fn correct(&mut self, _req: &CorrectRequest, _cancel: &AtomicBool) -> Result<Correction, BrainError> {
        Err(BrainError::NoLanguageModel)
    }
    /// The language model came up with the sentence-correction adapter loaded in it (but not applied: the engine asks for it per request),
    /// or without. The default ignores the adapter.
    fn set_llm_adapter(&mut self, url: Option<&str>, _adapter: bool) {
        self.set_llm(url)
    }
    /// A chat session's earlier texts, for its cache; `own` says which of them the person wrote.
    fn session(&mut self, session: &str, texts: &[String], own: Option<&[bool]>);
    /// Lets go of the models (memory is given back).
    fn unload(&mut self);
}

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    /// A request that waited this long is dropped: 2 s.
    pub queue: Duration,
    /// A decode that took this long is cancelled: 10 s.
    pub decode: Duration,
    /// The models are unloaded after this long without a request: 10 min.
    pub idle: Duration,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        WorkerConfig { queue: Duration::from_secs(2), decode: Duration::from_secs(10), idle: Duration::from_secs(10 * 60) }
    }
}

/// What a request came to.
#[derive(Debug)]
pub enum JobResult {
    Answer(Box<Answer>),
    /// A correction (`correct`).
    Correction(Box<Correction>),
    /// A newer request of the tab, a cancel, it waited too long, or it decoded too long.
    Dropped,
    /// A correction that gave way to suggestions: one of another box began while it decoded, or it waited too long behind them.
    Busy,
    /// A correction without the language model's adapter.
    NoLanguageModel,
    Failed(String),
}

impl From<Answer> for JobResult {
    fn from(a: Answer) -> JobResult {
        JobResult::Answer(Box::new(a))
    }
}

/// What a job asks for.
enum Work {
    Suggest(SuggestRequest),
    Correct(CorrectRequest),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerEvent {
    /// The models were unloaded after the idle time.
    Unloaded,
    /// The brain panicked: it was unloaded, and why (never any text).
    Crashed(String),
}

pub type JobId = u64;

struct Job {
    id: JobId,
    work: Work,
    tab: Option<String>,
    queued_at: Instant,
    cancel: Arc<AtomicBool>,
    reply: oneshot::Sender<JobResult>,
}

struct Running {
    id: JobId,
    tab: Option<String>,
    started: Instant,
    cancel: Arc<AtomicBool>,
    /// The result is a drop, whatever the brain made of it.
    dropped: Arc<AtomicBool>,
    /// It is a correction, and the result is `Busy` rather than a drop (a suggestion of another box came).
    busy: Arc<AtomicBool>,
    correcting: bool,
}

enum Control {
    Load(Box<LoadSpec>, oneshot::Sender<Result<BrainLoaded, String>>),
    SetLlm(Option<String>, bool),
    Session(String, Vec<String>, Option<Vec<bool>>),
    Unload,
}

struct State {
    control: VecDeque<Control>,
    queue: VecDeque<Job>,
    /// Corrections: they go after every suggestion, whatever came later.
    later: VecDeque<Job>,
    running: Option<Running>,
    shutdown: bool,
    loaded: bool,
    last_activity: Instant,
    next_id: JobId,
}

struct Shared {
    state: Mutex<State>,
    /// The engine's thread waits here for work.
    work: Condvar,
    /// The clock's thread waits here for a deadline.
    tick: Condvar,
    cfg: WorkerConfig,
    on_event: Box<dyn Fn(WorkerEvent) + Send + Sync>,
}

pub struct Worker {
    shared: Arc<Shared>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

fn lock(s: &Shared) -> MutexGuard<'_, State> {
    s.state.lock().unwrap_or_else(|e| e.into_inner())
}

impl Worker {
    /// Starts the threads. The brain is made on the engine's thread.
    pub fn spawn(make: crate::seams::BrainFactory, cfg: WorkerConfig, on_event: impl Fn(WorkerEvent) + Send + Sync + 'static) -> Worker {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                control: VecDeque::new(),
                queue: VecDeque::new(),
                later: VecDeque::new(),
                running: None,
                shutdown: false,
                loaded: false,
                last_activity: Instant::now(),
                next_id: 1,
            }),
            work: Condvar::new(),
            tick: Condvar::new(),
            cfg,
            on_event: Box::new(on_event),
        });
        let s1 = shared.clone();
        let engine = std::thread::Builder::new()
            .name("grayling-engine".into())
            .spawn(move || engine_loop(&s1, make()))
            .expect("the engine's thread");
        let s2 = shared.clone();
        let clock = std::thread::Builder::new().name("grayling-clock".into()).spawn(move || clock_loop(&s2)).expect("the clock's thread");
        Worker { shared, threads: Mutex::new(vec![engine, clock]) }
    }

    fn wake(&self) {
        self.shared.work.notify_all();
        self.shared.tick.notify_all();
    }

    /// Loads (or loads again: the engine swaps in what it built). The answer comes when it is done.
    pub fn load(&self, spec: LoadSpec) -> oneshot::Receiver<Result<BrainLoaded, String>> {
        let (tx, rx) = oneshot::channel();
        lock(&self.shared).control.push_back(Control::Load(Box::new(spec), tx));
        self.wake();
        rx
    }

    pub fn set_llm(&self, url: Option<String>) {
        self.set_llm_adapter(url, false);
    }

    /// The language model's address, and whether the correction adapter is loaded in it.
    pub fn set_llm_adapter(&self, url: Option<String>, adapter: bool) {
        lock(&self.shared).control.push_back(Control::SetLlm(url, adapter));
        self.wake();
    }

    pub fn session(&self, session: String, texts: Vec<String>, own: Option<Vec<bool>>) {
        lock(&self.shared).control.push_back(Control::Session(session, texts, own));
        self.wake();
    }

    /// Queues a suggestion. `tab` is the key of its text box: an earlier request with the same key is dropped, waiting or running (a
    /// correction of the box too: the person has typed on). A correction that is decoding gives way at once, whatever box it is for:
    /// a suggestion is never held up by one.
    pub fn submit(&self, req: SuggestRequest, tab: Option<String>) -> (JobId, oneshot::Receiver<JobResult>) {
        let (tx, rx) = oneshot::channel();
        let mut st = lock(&self.shared);
        let id = st.next_id;
        st.next_id += 1;
        if let Some(t) = &tab {
            let mut kept = VecDeque::with_capacity(st.queue.len());
            for j in st.queue.drain(..) {
                if j.tab.as_deref() == Some(t) {
                    let _ = j.reply.send(JobResult::Dropped);
                } else {
                    kept.push_back(j);
                }
            }
            st.queue = kept;
            let mut kept = VecDeque::with_capacity(st.later.len());
            for j in st.later.drain(..) {
                if j.tab.as_deref() == Some(t) {
                    let _ = j.reply.send(JobResult::Dropped);
                } else {
                    kept.push_back(j);
                }
            }
            st.later = kept;
            if let Some(r) = &st.running
                && r.tab.as_deref() == Some(t)
            {
                r.dropped.store(true, Ordering::SeqCst);
                r.cancel.store(true, Ordering::SeqCst);
            }
        }
        if let Some(r) = &st.running
            && r.correcting
            && !r.cancel.load(Ordering::SeqCst)
        {
            r.busy.store(true, Ordering::SeqCst);
            r.cancel.store(true, Ordering::SeqCst);
        }
        st.last_activity = Instant::now();
        st.queue.push_back(Job {
            id,
            work: Work::Suggest(req),
            tab,
            queued_at: Instant::now(),
            cancel: Arc::new(AtomicBool::new(false)),
            reply: tx,
        });
        drop(st);
        self.wake();
        (id, rx)
    }

    /// Queues a correction, after every suggestion. An earlier correction of the same box is dropped, waiting or running.
    pub fn submit_correct(&self, req: CorrectRequest, tab: Option<String>) -> (JobId, oneshot::Receiver<JobResult>) {
        let (tx, rx) = oneshot::channel();
        let mut st = lock(&self.shared);
        let id = st.next_id;
        st.next_id += 1;
        if let Some(t) = &tab {
            let mut kept = VecDeque::with_capacity(st.later.len());
            for j in st.later.drain(..) {
                if j.tab.as_deref() == Some(t) {
                    let _ = j.reply.send(JobResult::Dropped);
                } else {
                    kept.push_back(j);
                }
            }
            st.later = kept;
            if let Some(r) = &st.running
                && r.correcting
                && r.tab.as_deref() == Some(t)
            {
                r.dropped.store(true, Ordering::SeqCst);
                r.cancel.store(true, Ordering::SeqCst);
            }
        }
        st.last_activity = Instant::now();
        st.later.push_back(Job {
            id,
            work: Work::Correct(req),
            tab,
            queued_at: Instant::now(),
            cancel: Arc::new(AtomicBool::new(false)),
            reply: tx,
        });
        drop(st);
        self.wake();
        (id, rx)
    }

    /// Drops a request that is no longer wanted: it leaves the queue, or its decode is stopped.
    pub fn cancel(&self, id: JobId) {
        let mut st = lock(&self.shared);
        if let Some(i) = st.queue.iter().position(|j| j.id == id) {
            if let Some(j) = st.queue.remove(i) {
                let _ = j.reply.send(JobResult::Dropped);
            }
        } else if let Some(i) = st.later.iter().position(|j| j.id == id) {
            if let Some(j) = st.later.remove(i) {
                let _ = j.reply.send(JobResult::Dropped);
            }
        } else if let Some(r) = &st.running
            && r.id == id
        {
            r.dropped.store(true, Ordering::SeqCst);
            r.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Drops everything waiting and stops what is decoding.
    pub fn drop_all(&self) {
        let mut st = lock(&self.shared);
        for j in st.queue.drain(..) {
            let _ = j.reply.send(JobResult::Dropped);
        }
        for j in st.later.drain(..) {
            let _ = j.reply.send(JobResult::Dropped);
        }
        if let Some(r) = &st.running {
            r.dropped.store(true, Ordering::SeqCst);
            r.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Lets go of the models: what waits is dropped, what decodes is stopped.
    pub fn unload(&self) {
        self.drop_all();
        lock(&self.shared).control.push_back(Control::Unload);
        self.wake();
    }

    /// A request or a warm-up used it: the idle time starts again.
    pub fn touch(&self) {
        lock(&self.shared).last_activity = Instant::now();
        self.wake();
    }

    pub fn is_loaded(&self) -> bool {
        lock(&self.shared).loaded
    }

    pub fn queued(&self) -> usize {
        let st = lock(&self.shared);
        st.queue.len() + st.later.len()
    }

    pub fn is_busy(&self) -> bool {
        let st = lock(&self.shared);
        st.running.is_some() || !st.queue.is_empty() || !st.later.is_empty() || !st.control.is_empty()
    }

    /// Ends the threads: what decodes is cancelled, and `grace` is waited for it to stop. False when the engine's thread did not
    /// stop in time (it is left to end with the process).
    pub fn shutdown(&self, grace: Duration) -> bool {
        {
            let mut st = lock(&self.shared);
            st.shutdown = true;
            for j in st.queue.drain(..) {
                let _ = j.reply.send(JobResult::Dropped);
            }
            for j in st.later.drain(..) {
                let _ = j.reply.send(JobResult::Dropped);
            }
            if let Some(r) = &st.running {
                r.dropped.store(true, Ordering::SeqCst);
                r.cancel.store(true, Ordering::SeqCst);
            }
        }
        self.wake();
        let end = Instant::now() + grace;
        let mut threads = self.threads.lock().unwrap();
        let mut clean = true;
        for t in threads.drain(..) {
            while !t.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            } else {
                clean = false;
            }
        }
        clean
    }

    /// Waits until nothing is queued or decoding (to finish what is being decoded before the host ends), at most `limit`.
    pub fn drain_blocking(&self, limit: Duration) {
        let end = Instant::now() + limit;
        while self.is_busy() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

enum Next {
    Control(Control),
    Job(Box<Job>, Arc<AtomicBool>, Arc<AtomicBool>),
    UnloadIdle,
    Stop,
}

fn engine_loop(sh: &Arc<Shared>, mut brain: Box<dyn Brain>) {
    loop {
        let next = {
            let mut st = lock(sh);
            loop {
                if st.shutdown {
                    break Next::Stop;
                }
                if let Some(c) = st.control.pop_front() {
                    break Next::Control(c);
                }
                // Suggestions first; a correction when none waits.
                let from_later = st.queue.is_empty();
                if let Some(j) = if from_later { st.later.pop_front() } else { st.queue.pop_front() } {
                    if j.queued_at.elapsed() > sh.cfg.queue {
                        let _ = j.reply.send(if from_later { JobResult::Busy } else { JobResult::Dropped });
                        continue;
                    }
                    let dropped = Arc::new(AtomicBool::new(false));
                    let busy = Arc::new(AtomicBool::new(false));
                    st.running = Some(Running {
                        id: j.id,
                        tab: j.tab.clone(),
                        started: Instant::now(),
                        cancel: j.cancel.clone(),
                        dropped: dropped.clone(),
                        busy: busy.clone(),
                        correcting: from_later,
                    });
                    sh.tick.notify_all();
                    break Next::Job(Box::new(j), dropped, busy);
                }
                if st.loaded {
                    let left = sh.cfg.idle.saturating_sub(st.last_activity.elapsed());
                    if left.is_zero() {
                        break Next::UnloadIdle;
                    }
                    st = sh.work.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
                } else {
                    st = sh.work.wait(st).unwrap_or_else(|e| e.into_inner());
                }
            }
        };
        match next {
            Next::Stop => {
                let _ = catch_unwind(AssertUnwindSafe(|| brain.unload()));
                return;
            }
            Next::UnloadIdle => {
                let _ = catch_unwind(AssertUnwindSafe(|| brain.unload()));
                lock(sh).loaded = false;
                (sh.on_event)(WorkerEvent::Unloaded);
            }
            Next::Control(Control::Load(spec, tx)) => {
                let r = catch_unwind(AssertUnwindSafe(|| brain.load(&spec)))
                    .unwrap_or_else(|_| Err("the engine stopped unexpectedly while loading".into()));
                {
                    let mut st = lock(sh);
                    st.loaded = r.is_ok() || st.loaded;
                    st.last_activity = Instant::now();
                }
                let _ = tx.send(r);
            }
            Next::Control(Control::SetLlm(url, adapter)) => {
                let _ = catch_unwind(AssertUnwindSafe(|| brain.set_llm_adapter(url.as_deref(), adapter)));
            }
            Next::Control(Control::Session(s, texts, own)) => {
                let _ = catch_unwind(AssertUnwindSafe(|| brain.session(&s, &texts, own.as_deref())));
            }
            Next::Control(Control::Unload) => {
                let _ = catch_unwind(AssertUnwindSafe(|| brain.unload()));
                lock(sh).loaded = false;
            }
            Next::Job(job, dropped, busy) => {
                let r = catch_unwind(AssertUnwindSafe(|| match &job.work {
                    Work::Suggest(req) => brain.suggest(req, &job.cancel).map(JobResult::from),
                    Work::Correct(req) => brain.correct(req, &job.cancel).map(|c| JobResult::Correction(Box::new(c))),
                }));
                let result = match r {
                    Err(_) => {
                        let _ = catch_unwind(AssertUnwindSafe(|| brain.unload()));
                        {
                            let mut st = lock(sh);
                            st.loaded = false;
                            st.running = None;
                        }
                        let _ = job.reply.send(JobResult::Failed("the engine stopped unexpectedly".into()));
                        (sh.on_event)(WorkerEvent::Crashed("the engine stopped unexpectedly (a panic while suggesting)".into()));
                        continue;
                    }
                    Ok(_) if dropped.load(Ordering::SeqCst) => JobResult::Dropped,
                    Ok(_) if busy.load(Ordering::SeqCst) => JobResult::Busy,
                    Ok(Ok(r)) => r,
                    Ok(Err(BrainError::Cancelled)) => JobResult::Dropped,
                    Ok(Err(BrainError::NoLanguageModel)) => JobResult::NoLanguageModel,
                    Ok(Err(BrainError::Failed(why))) => JobResult::Failed(why),
                };
                {
                    let mut st = lock(sh);
                    st.running = None;
                    st.last_activity = Instant::now();
                }
                let _ = job.reply.send(result);
            }
        }
    }
}

/// Drops what has waited too long and cancels what has decoded too long.
fn clock_loop(sh: &Arc<Shared>) {
    let mut st = lock(sh);
    loop {
        if st.shutdown {
            return;
        }
        let now = Instant::now();
        // Waiting too long.
        let mut kept = VecDeque::with_capacity(st.queue.len());
        for j in st.queue.drain(..) {
            if now.duration_since(j.queued_at) >= sh.cfg.queue {
                let _ = j.reply.send(JobResult::Dropped);
            } else {
                kept.push_back(j);
            }
        }
        st.queue = kept;
        let mut kept = VecDeque::with_capacity(st.later.len());
        for j in st.later.drain(..) {
            if now.duration_since(j.queued_at) >= sh.cfg.queue {
                let _ = j.reply.send(JobResult::Busy);
            } else {
                kept.push_back(j);
            }
        }
        st.later = kept;
        // Decoding too long.
        if let Some(r) = &st.running
            && now.duration_since(r.started) >= sh.cfg.decode
        {
            r.dropped.store(true, Ordering::SeqCst);
            r.cancel.store(true, Ordering::SeqCst);
        }
        let mut next: Option<Duration> = None;
        let mut soonest = |d: Duration| next = Some(next.map_or(d, |n| n.min(d)));
        for j in st.queue.iter().chain(st.later.iter()) {
            soonest(sh.cfg.queue.saturating_sub(now.duration_since(j.queued_at)));
        }
        if let Some(r) = &st.running
            && !r.cancel.load(Ordering::SeqCst)
        {
            soonest(sh.cfg.decode.saturating_sub(now.duration_since(r.started)));
        }
        st = match next {
            Some(d) => sh.tick.wait_timeout(st, d.max(Duration::from_millis(1))).unwrap_or_else(|e| e.into_inner()).0,
            None => sh.tick.wait(st).unwrap_or_else(|e| e.into_inner()),
        };
    }
}
