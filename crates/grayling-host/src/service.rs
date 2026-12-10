//! The state of the host: who is connected, what they claim and watch, the settings, setting up, loading the engine, the language
//! model's server, failures and their retries, the status and when it is sent, and when the host ends. A port of Hydor's
//! server/suggest/service.ts for all clients at once; the limits and the texts of the states are that file's.
//!
//! It works as that file does: one lock around the state (never held across an await), tasks for what takes time, and a counter
//! (`epoch`) that a task checks after each await, so that one a stop has passed over gives up and leaves nothing behind.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use grayling_protocol::messages::*;
use grayling_protocol::paths::Paths;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::conn::ConnHandle;
use crate::llama::{Llama, LlamaConfig, StartOptions};
use crate::log;
use crate::procs::Procs;
use crate::seams::*;
use crate::worker::{JobResult, LoadSpec, Worker, WorkerConfig, WorkerEvent};

/// Free memory the engine needs to load (the small model: about 0.6 GB loaded).
pub const WORKER_NEED_MB: u64 = 1024;
/// Memory the language model needs: 2.5 GB free, on a computer of at least 8 GB (a computer sold as 8 GB reports 7.7).
pub const LLM_NEED_MB: u64 = 2560;
pub const LLM_TOTAL_MB: u64 = 7680;
const MB: u64 = 1024 * 1024;
/// How long after a try to fetch the word list the next one waits.
const WORDS_RETRY: Duration = Duration::from_secs(30 * 60);

/// How long the n-th failure in a row waits to be tried again: ten minutes, doubled each time, at most a day.
pub fn retry_after(n: u32) -> Duration {
    retry_after_with(Duration::from_secs(600), Duration::from_secs(24 * 3600), n)
}

pub fn retry_after_with(base: Duration, max: Duration, n: u32) -> Duration {
    let mult = 2u32.saturating_pow(n.saturating_sub(1).min(20));
    base.saturating_mul(mult).min(max)
}

/// Every wait and limit of the host, with the defaults of the specification. Tests make them short; a program started by a test
/// takes them from `GRAYLING_TEST_TIMINGS` (`name=milliseconds,…`).
#[derive(Debug, Clone)]
pub struct Timings {
    /// A connection that has not said hello is closed after this: 10 s.
    pub hello: Duration,
    /// The status is sent at most this often: 150 ms.
    pub coalesce: Duration,
    /// The host ends when no client has been connected for this long (and nothing is being learned): 10 min.
    pub idle_exit: Duration,
    /// A host younger than this refuses to be replaced: 10 s.
    pub replace_min_age: Duration,
    /// A host that is replaced ends within this: 5 s.
    pub replace_deadline: Duration,
    /// Another client asked about the same text this recently: `elsewhere`: 2 s.
    pub elsewhere: Duration,
    /// The desktop app's request (the input method's) waits this long for another client's request about the same text, while a box
    /// of another client is in use (`box_active`): 120 ms.
    pub elsewhere_wait: Duration,
    /// A box of another client (a page, Hydor) counts as in use for this long after its last request or focus: 5 s.
    pub box_active: Duration,
    /// The engine's load is given this long: 3 min.
    pub load: Duration,
    /// Memory found short is not asked about again for this long: 30 s.
    pub short_memory: Duration,
    /// The language model is not tried again by requests sooner than this: 20 s.
    pub llm_retry: Duration,
    /// The first failure's wait before a retry (doubled each time): 10 min.
    pub retry_base: Duration,
    pub retry_max: Duration,
    pub worker: WorkerConfig,
    pub llama: LlamaConfig,
}

impl Default for Timings {
    fn default() -> Self {
        Timings {
            hello: Duration::from_secs(10),
            coalesce: Duration::from_millis(150),
            idle_exit: Duration::from_secs(600),
            replace_min_age: Duration::from_secs(10),
            replace_deadline: Duration::from_secs(5),
            elsewhere: Duration::from_secs(2),
            elsewhere_wait: Duration::from_millis(120),
            box_active: Duration::from_secs(5),
            load: Duration::from_secs(180),
            short_memory: Duration::from_secs(30),
            llm_retry: Duration::from_secs(20),
            retry_base: Duration::from_secs(600),
            retry_max: Duration::from_secs(24 * 3600),
            worker: WorkerConfig::default(),
            llama: LlamaConfig::default(),
        }
    }
}

impl Timings {
    /// The defaults, with `GRAYLING_TEST_TIMINGS` laid over them. Names: hello, coalesce, idle_exit, replace_min_age,
    /// replace_deadline, elsewhere, load, short_memory, llm_retry, retry_base, retry_max, queue, decode, worker_idle, llama_load,
    /// llama_idle, llama_gap, llama_poll.
    pub fn from_env() -> Timings {
        let mut t = Timings::default();
        if let Ok(s) = std::env::var("GRAYLING_TEST_TIMINGS") {
            t.apply(&s);
        }
        t
    }

    pub fn apply(&mut self, spec: &str) {
        for part in spec.split(',') {
            let Some((k, v)) = part.split_once('=') else { continue };
            let Ok(ms) = v.trim().parse::<u64>() else { continue };
            let d = Duration::from_millis(ms);
            match k.trim() {
                "hello" => self.hello = d,
                "coalesce" => self.coalesce = d,
                "idle_exit" => self.idle_exit = d,
                "replace_min_age" => self.replace_min_age = d,
                "replace_deadline" => self.replace_deadline = d,
                "elsewhere" => self.elsewhere = d,
                "elsewhere_wait" => self.elsewhere_wait = d,
                "box_active" => self.box_active = d,
                "load" => self.load = d,
                "short_memory" => self.short_memory = d,
                "llm_retry" => self.llm_retry = d,
                "retry_base" => self.retry_base = d,
                "retry_max" => self.retry_max = d,
                "queue" => self.worker.queue = d,
                "decode" => self.worker.decode = d,
                "worker_idle" => self.worker.idle = d,
                "llama_load" => self.llama.load = d,
                "llama_idle" => self.llama.idle = d,
                "llama_gap" => self.llama.restart_gap = d,
                "llama_poll" => self.llama.poll = d,
                _ => {}
            }
        }
    }
}

#[derive(Clone)]
pub struct Config {
    pub paths: Paths,
    pub timings: Timings,
    /// The version of this program, as hello says it.
    pub version: String,
    /// `GRAYLING=off`: everything is off (tests, demos).
    pub off: bool,
}

/// Why the host ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// No client for a while, and nothing being learned.
    Idle,
    /// A client asked.
    Stop,
    /// A client with a newer program asked it to hand over.
    Replaced,
    /// SIGTERM, Ctrl-C.
    Signal,
}

pub type ConnId = u64;

struct ConnInfo {
    who: Who,
    version: String,
    since: u64,
    handle: ConnHandle,
    watch: HashSet<String>,
    claims: Vec<App>,
    /// Requests in flight: the key of the request's id, and its job.
    inflight: HashMap<String, crate::worker::JobId>,
}

struct Failure {
    why: String,
    at: Instant,
}

struct Inner {
    conns: HashMap<ConnId, ConnInfo>,
    next_conn: ConnId,
    idle_since: Option<Instant>,
    settings: Settings,
    /// Setting up: the progress text.
    setting_up: Option<String>,
    ensuring: bool,
    loading: bool,
    loaded: Option<LoadedKey>,
    epoch: u64,
    failure: Option<Failure>,
    failed_times: u32,
    crashes: VecDeque<Instant>,
    short: Option<(u64, u64)>,
    mem_short_until: Option<Instant>,
    llm_tried: Option<Instant>,
    llm_starting: bool,
    llm_epoch: u64,
    llm_prep_failed: HashMap<Quant, (Instant, u32)>,
    /// When the word list was last fetched for (it is tried again after a while, not at every request).
    words_tried: Option<Instant>,
    /// The same for the sentence-correction files.
    correct_tried: Option<Instant>,
    llm_given: Option<String>,
    notify_pending: bool,
    requests: u64,
    times: VecDeque<u64>,
    recent: VecDeque<(Vec<char>, Who, Instant)>,
    /// Boxes (the tab) whose partial text was taken for another client's a moment ago: the next requests of the box are too (a text put together
    /// from keys restarts after a click and is short for a while).
    partial_tabs: HashMap<String, Instant>,
    /// When a box of another client than the desktop app and the command line last asked or got the focus.
    boxes_at: Option<Instant>,
    replaced: bool,
    ending: bool,
    started: Instant,
}

/// What the engine has loaded: the key it was loaded with, and what it said.
struct LoadedKey {
    key: String,
    info: crate::worker::BrainLoaded,
}

/// The answer to a request, and what is to follow it.
pub struct Reply {
    pub body: Result<Value, WireError>,
    /// The host ends after this answer has been sent.
    pub end: Option<End>,
}

impl Reply {
    fn ok(v: Value) -> Reply {
        Reply { body: Ok(v), end: None }
    }
    fn done() -> Reply {
        Reply::ok(json!({ "ok": true }))
    }
    fn err(e: WireError) -> Reply {
        Reply { body: Err(e), end: None }
    }
}

pub struct Service {
    pub(crate) cfg: Config,
    setup: Arc<dyn Setup>,
    store: Arc<dyn Store>,
    learn: Arc<dyn Learn>,
    adopt: Arc<dyn Adopter>,
    memory: Arc<dyn crate::memory::MemoryProbe>,
    /// The computer's memory does not change: asked once (on a Mac that is a program run).
    total_mb: std::sync::OnceLock<Option<u64>>,
    /// What the host and llama-server hold (resident): looked at most every 5 s, however many statuses are asked for.
    held_mb: Mutex<Option<(std::time::Instant, MemoryStatus)>>,
    worker: Worker,
    llama: Arc<Llama>,
    procs: Arc<Procs>,
    handle: Handle,
    me: Weak<Service>,
    inner: Mutex<Inner>,
    end: watch::Sender<Option<End>>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Threads for the language model's server: the setting, else the smaller of 4 and half the cores.
pub fn llm_threads(s: &Settings) -> usize {
    if s.threads > 0 {
        return s.threads as usize;
    }
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
    (cores / 2).clamp(1, 4)
}

/// Threads for the small model: 2, or the setting (at most 4).
pub fn engine_threads(s: &Settings) -> usize {
    if s.threads > 0 { (s.threads as usize).min(4) } else { 2 }
}

fn mb(bytes: u64) -> u64 {
    bytes / MB
}

fn gb(mb: u64) -> String {
    format!("{:.1}", mb as f64 / 1024.0)
}

/// A kept word, checked: letters, marks and apostrophes only, 1 to 64 characters; lower case.
pub fn clean_word(w: &str) -> Option<String> {
    let w = w.trim();
    let n = w.chars().count();
    let mark = |c: char| matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x064B..=0x065F | 0x0900..=0x0903 | 0x093A..=0x094F);
    ((1..=64).contains(&n) && w.chars().all(|c| c.is_alphabetic() || mark(c) || matches!(c, '\'' | '’' | 'ʼ'))).then(|| w.to_lowercase())
}

fn id_key(id: &Id) -> String {
    match id {
        Value::Number(n) => n.to_string(),
        v => v.to_string(),
    }
}

impl Service {
    /// Starts the service. `handle` is the runtime that runs its tasks (it is used from the engine's thread too).
    pub fn new(cfg: Config, parts: Parts, handle: Handle, end: watch::Sender<Option<End>>) -> Arc<Service> {
        let procs = Arc::new(Procs::new(&cfg.paths.pids));
        let Parts { brain, setup, store, learn, adopt, memory } = parts;
        let settings = store.settings();
        setup.set_mirror(&settings.mirror);
        let svc = Arc::new_cyclic(|me: &Weak<Service>| {
            let w = me.clone();
            let worker = Worker::spawn(brain, cfg.timings.worker.clone(), move |ev| {
                if let Some(s) = w.upgrade() {
                    s.worker_event(ev);
                }
            });
            let w = me.clone();
            let llama = Llama::new(
                cfg.timings.llama.clone(),
                procs.clone(),
                Arc::new(move || {
                    if let Some(s) = w.upgrade() {
                        s.llama_changed();
                    }
                }),
            );
            Service {
                cfg: cfg.clone(),
                setup,
                store,
                learn,
                adopt,
                memory,
                total_mb: std::sync::OnceLock::new(),
                held_mb: Mutex::new(None),
                worker,
                llama,
                procs,
                handle,
                me: me.clone(),
                inner: Mutex::new(Inner {
                    conns: HashMap::new(),
                    next_conn: 1,
                    idle_since: Some(Instant::now()),
                    settings,
                    setting_up: None,
                    ensuring: false,
                    loading: false,
                    loaded: None,
                    epoch: 0,
                    failure: None,
                    failed_times: 0,
                    crashes: VecDeque::new(),
                    short: None,
                    mem_short_until: None,
                    llm_tried: None,
                    llm_starting: false,
                    llm_epoch: 0,
                    llm_prep_failed: HashMap::new(),
                    words_tried: None,
                    correct_tried: None,
                    llm_given: None,
                    notify_pending: false,
                    requests: 0,
                    times: VecDeque::new(),
                    recent: VecDeque::new(),
                    partial_tabs: HashMap::new(),
                    boxes_at: None,
                    replaced: false,
                    ending: false,
                    started: Instant::now(),
                }),
                end,
            }
        });
        svc.learn.bind(Arc::new(Hooks(Arc::downgrade(&svc))));
        svc.learn.attach_procs(svc.procs.clone());
        svc
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn procs(&self) -> &Arc<Procs> {
        &self.procs
    }

    pub fn llama(&self) -> &Arc<Llama> {
        &self.llama
    }

    pub fn worker(&self) -> &Worker {
        &self.worker
    }

    fn arc(&self) -> Option<Arc<Service>> {
        self.me.upgrade()
    }

    // ---- who is connected ------------------------------------------------------------------------------------------------

    /// A connection said hello: it is counted from now on.
    pub fn register(&self, hello: &Hello, handle: ConnHandle) -> Result<(ConnId, HelloAnswer), WireError> {
        if !PROTOCOLS.contains(&hello.protocol) {
            return Err(WireError::new(code::PROTOCOL, format!("protocol {} is not spoken here", hello.protocol)));
        }
        hello.check().map_err(WireError::bad)?;
        let mut g = self.lock();
        if g.replaced {
            return Err(WireError::new(code::REPLACED, "this host is being replaced; connect again"));
        }
        if g.ending {
            return Err(WireError::new(code::FAILED, "this host is ending; connect again"));
        }
        let id = g.next_conn;
        g.next_conn += 1;
        g.idle_since = None;
        g.conns.insert(
            id,
            ConnInfo {
                who: Who { client: hello.client.clone(), instance: hello.instance.clone() },
                version: hello.version.clone(),
                since: now_ms(),
                handle,
                watch: HashSet::new(),
                claims: Vec::new(),
                inflight: HashMap::new(),
            },
        );
        log::line(&format!(
            "connected: {} {} (client version {})",
            hello.client,
            if hello.instance.is_empty() { "-" } else { "instance" },
            hello.version
        ));
        // (The lock is let go first: setting up takes it.)
        drop(g);
        self.resume_setup();
        Ok((id, HelloAnswer { protocol: PROTOCOL, engine: self.cfg.version.clone(), pid: std::process::id() }))
    }

    /// Someone who has used word suggestions does not wait for a keystroke to get the model set up again. After an update that pins
    /// another revision the old one's folder does not count, and the state says "Getting ready"; but the apps send nothing while it
    /// says so (they ask for suggestions only when the engine is starting or ready), so nothing would ever start it. Nothing is
    /// downloaded for someone who never used it: that waits for the first box they type in.
    fn resume_setup(&self) {
        if self.cfg.off {
            return;
        }
        // Nothing to look at while the engine is loaded or set-up is under way: the state is asked for often, and the folder is not.
        {
            let g = self.lock();
            if g.loaded.is_some() || g.ensuring {
                return;
            }
        }
        if self.used() && self.setup.ready().is_err() {
            self.kick_ensure();
        }
    }

    /// A connection ended: its claims go, what it asked for is dropped.
    pub fn unregister(&self, id: ConnId) {
        let (had_claims, jobs, name) = {
            let mut g = self.lock();
            let Some(c) = g.conns.remove(&id) else { return };
            if g.conns.is_empty() {
                g.idle_since = Some(Instant::now());
            }
            (!c.claims.is_empty(), c.inflight.into_values().collect::<Vec<_>>(), c.who.client)
        };
        for j in jobs {
            self.worker.cancel(j);
        }
        self.learn.disconnected(id);
        log::line(&format!("disconnected: {name}"));
        if had_claims {
            self.send_claims();
        }
        self.changed();
    }

    pub fn connected(&self) -> usize {
        self.lock().conns.len()
    }

    /// The host has been without clients for this long (None while one is connected).
    pub fn idle_for(&self) -> Option<Duration> {
        self.lock().idle_since.map(|t| t.elapsed())
    }

    pub fn learning_active(&self) -> bool {
        self.learn.active()
    }

    /// Everyone's claims, one list.
    fn all_claims(g: &Inner) -> Vec<App> {
        let mut out: Vec<App> = Vec::new();
        let mut ids: Vec<_> = g.conns.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            for a in &g.conns[&id].claims {
                if !out.contains(a) {
                    out.push(a.clone());
                }
            }
        }
        out
    }

    fn send_claims(&self) {
        let (line, targets) = {
            let g = self.lock();
            let line = Event::Claims(Service::all_claims(&g)).to_line();
            (line, g.conns.values().filter(|c| c.watch.contains("claims")).map(|c| c.handle.clone()).collect::<Vec<_>>())
        };
        for t in targets {
            t.send(line.clone());
        }
    }

    // ---- the state -------------------------------------------------------------------------------------------------------

    /// Something in the status changed: the clients that watch it hear within `coalesce` (the first change starts the wait, the
    /// changes in it are one message).
    pub fn changed(&self) {
        {
            let mut g = self.lock();
            if g.notify_pending {
                return;
            }
            g.notify_pending = true;
        }
        let Some(me) = self.arc() else { return };
        let wait = self.cfg.timings.coalesce;
        self.handle.spawn(async move {
            tokio::time::sleep(wait).await;
            me.broadcast_state();
        });
    }

    fn broadcast_state(&self) {
        let targets: Vec<(ConnHandle, Who)> = {
            let mut g = self.lock();
            g.notify_pending = false;
            g.conns.values().filter(|c| c.watch.contains("state")).map(|c| (c.handle.clone(), c.who.clone())).collect()
        };
        for (h, who) in targets {
            h.send(Event::State(Box::new(self.state_for(&who))).to_line());
        }
    }

    pub fn state_for(&self, who: &Who) -> StateAnswer {
        let settings = self.lock().settings.clone();
        StateAnswer { status: self.status_for(who, &settings), settings }
    }

    fn used(&self) -> bool {
        self.store.used_at().is_some()
    }

    fn mark_used(&self) {
        if !self.used() {
            self.store.mark_used(now_ms());
            self.changed();
        }
    }

    fn model_status(&self, g: &Inner) -> ModelStatus {
        let personal = self.setup.ready().ok().and_then(|p| p.personal);
        match personal {
            Some(p) => ModelStatus {
                kind: "personal".into(),
                trained_at: Some(p.trained_at),
                tokens: p.tokens,
                languages: p.languages.or_else(|| g.loaded.as_ref().map(|l| l.info.languages.clone()).filter(|l| !l.is_empty())),
            },
            None => ModelStatus { kind: "base".into(), trained_at: None, tokens: None, languages: None },
        }
    }

    fn total_mb(&self) -> Option<u64> {
        *self.total_mb.get_or_init(|| self.memory.total().map(mb))
    }

    fn llm_status(&self, s: &Settings) -> LlmStatus {
        let l = self.llama.status();
        // (Too little free memory is a state the server's own record keeps, with the numbers: Hydor's service.ts let it fall back to
        // "off" with the text; the protocol has the state.)
        if matches!(l.state, LlmState::Ready | LlmState::Starting | LlmState::Failed | LlmState::Memory) {
            return l;
        }
        if let Some(why) = self.setup.llm_absent() {
            return LlmStatus::with(LlmState::Off, why);
        }
        if s.llm == LlmMode::Off {
            return LlmStatus::with(LlmState::Off, "Turned off in the settings");
        }
        if let Some(why) = self.setup.llm_unsupported() {
            return LlmStatus::with(LlmState::Failed, why);
        }
        let total = self.total_mb();
        if let (LlmMode::Auto, Some(t)) = (s.llm, total)
            && t < LLM_TOTAL_MB
        {
            return LlmStatus {
                total_mb: Some(t),
                need_mb: Some(8192),
                ..LlmStatus::with(
                    LlmState::Memory,
                    format!(
                        "This computer has {} GB of memory; the language model needs at least 8 GB (set it to On to use it anyway)",
                        gb(t)
                    ),
                )
            };
        }
        LlmStatus::with(
            LlmState::Off,
            l.detail.unwrap_or_else(|| "Starts when you type, and stops after half an hour without a suggestion".into()),
        )
    }

    /// Whether a sentence can be corrected now: the language model runs with its adapter in it; else why not.
    fn correct_status(&self, llm: &LlmStatus) -> Option<LlmStatus> {
        if self.cfg.off {
            return None;
        }
        if let Some(s) = self.setup.correct_note() {
            return Some(s);
        }
        if llm.state == LlmState::Ready && self.llama.running() {
            return Some(if self.llama.adapter() {
                LlmStatus::of(LlmState::Ready)
            } else if !self.setup.correct_published() {
                LlmStatus::with(LlmState::Off, "The sentence-correction model is not published yet")
            } else if self.setup.correct_files().is_none() {
                LlmStatus::with(LlmState::Off, "The sentence-correction model has not been downloaded")
            } else {
                LlmStatus::with(LlmState::Failed, "The language model could not load the sentence-correction model")
            });
        }
        let detail = llm.detail.clone().unwrap_or_else(|| "It needs the language model".into());
        Some(LlmStatus { detail: Some(detail), ..llm.clone() })
    }

    /// What setting up downloads, as the waiting text says it: "about 1.2 GB", or "about 0.3 GB" without the language model (turned
    /// off, no build of llama.cpp for this system, or a computer too small for it).
    fn download_text(&self, s: &Settings) -> String {
        let with_llm = self.setup.llm_absent().is_none()
            && s.llm != LlmMode::Off
            && self.setup.llm_unsupported().is_none()
            && !(s.llm == LlmMode::Auto && self.total_mb().is_some_and(|t| t < LLM_TOTAL_MB));
        let quant = if with_llm { Some(s.quant) } else { None };
        match self.setup.download_mb(quant) {
            Some(m) => format!("about {:.1} GB", (m as f64 / 1024.0 * 10.0).round() / 10.0),
            None if with_llm => "about 1.2 GB".to_string(),
            None => "about 0.3 GB".to_string(),
        }
    }

    fn status_for(&self, who: &Who, s: &Settings) -> Status {
        let (usage, thresholds) = self.store.usage(who);
        let kept = self.store.kept_count();
        let training = self.learn.training();
        let set_up = self.setup.ready().is_ok();
        let unsupported = self.setup.unsupported();
        let used = self.used();
        let g = self.lock();
        let (state, detail) = if self.cfg.off {
            (State::Off, Some("Word suggestions are off on this computer (GRAYLING=off)".to_string()))
        } else if let Some(u) = unsupported {
            (State::Failed, Some(u))
        } else if let Some(d) = &g.setting_up {
            (State::SettingUp, Some(d.clone()))
        } else if let Some(f) = &g.failure {
            (State::Failed, Some(f.why.clone()))
        } else if g.loading && g.loaded.is_none() {
            (State::Starting, Some("Loading the language models".into()))
        } else if !set_up && !g.ensuring {
            if used {
                (State::SettingUp, Some("Getting ready".into()))
            } else {
                (
                    State::Waiting,
                    Some(format!("Sets itself up the first time you type in a text box (it downloads {})", self.download_text(s))),
                )
            }
        } else {
            let detail = if g.loaded.is_some() {
                None
            } else if let Some((free, need)) = g.short {
                Some(format!("Waiting for memory: {} GB free, it needs {} GB", gb(free), gb(need)))
            } else {
                Some("Starts when you type, and stops after a few idle minutes".into())
            };
            (State::Ready, detail)
        };
        let stats = (g.requests > 0).then(|| {
            let mut t: Vec<u64> = g.times.iter().copied().collect();
            t.sort_unstable();
            let at = |q: f64| t.get(((t.len() as f64 * q).floor() as usize).min(t.len().saturating_sub(1))).copied();
            Stats { requests: g.requests, p50_ms: at(0.5), p90_ms: at(0.9) }
        });
        let model = self.model_status(&g);
        drop(g);
        let setup = if state == State::SettingUp {
            self.setup.downloading().map(|(what, done, total)| SetupStatus { what, done, total })
        } else {
            None
        };
        let memory = self.held_memory();
        let llm = self.llm_status(s);
        Status {
            state,
            detail,
            setup,
            memory,
            llm: llm.clone(),
            correct: self.correct_status(&llm),
            model,
            training,
            stats,
            usage,
            thresholds,
            kept,
            engine: self.cfg.version.clone(),
        }
    }

    /// The host's own resident memory and llama-server's, in MB; looked at again only when the last look is 5 s old.
    fn held_memory(&self) -> Option<MemoryStatus> {
        let mut at = self.held_mb.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((t, m)) = *at
            && t.elapsed() < Duration::from_secs(5)
        {
            return Some(m);
        }
        let m =
            MemoryStatus { host_mb: crate::memory::own_rss_mb()?, llm_mb: self.llama.pid().and_then(crate::memory::rss_mb).unwrap_or(0) };
        *at = Some((std::time::Instant::now(), m));
        Some(m)
    }

    // ---- failures ---------------------------------------------------------------------------------------------------------

    fn fail(&self, why: &str) {
        {
            let mut g = self.lock();
            g.failure = Some(Failure { why: why.to_string(), at: Instant::now() });
            g.failed_times += 1;
        }
        log::line(&format!("failed: {why}"));
        self.changed();
    }

    /// Whether a failure still stands (it is let go of once its wait has passed).
    fn failure_standing(&self) -> Option<String> {
        let mut g = self.lock();
        let t = &self.cfg.timings;
        match &g.failure {
            Some(f) if f.at.elapsed() < retry_after_with(t.retry_base, t.retry_max, g.failed_times) => Some(f.why.clone()),
            Some(_) => {
                g.failure = None;
                g.crashes.clear();
                None
            }
            None => None,
        }
    }

    pub fn failed_times(&self) -> u32 {
        self.lock().failed_times
    }

    fn worker_event(&self, ev: WorkerEvent) {
        match ev {
            WorkerEvent::Unloaded => {
                log::line("the models were unloaded after the idle time");
                let mut g = self.lock();
                g.loaded = None;
                g.llm_given = None;
                drop(g);
                self.changed();
            }
            WorkerEvent::Crashed(why) => {
                let many = {
                    let mut g = self.lock();
                    g.loaded = None;
                    g.llm_given = None;
                    let now = Instant::now();
                    g.crashes.push_back(now);
                    while g.crashes.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(600)) {
                        g.crashes.pop_front();
                    }
                    g.crashes.len() >= 3
                };
                log::line(&format!("the engine crashed: {why}"));
                if many {
                    self.fail(&why);
                } else {
                    self.changed();
                }
            }
        }
    }

    // ---- setting up and loading --------------------------------------------------------------------------------------------

    fn load_key(&self, paths: &SetupPaths, s: &Settings) -> String {
        json!([
            paths.personal.as_ref().map(|p| p.trained_at.max(1)).unwrap_or(0),
            engine_threads(s),
            paths.model_dir,
            paths.words,
            self.setup.correct_files().map(|f| (f.gate, f.vocab))
        ])
        .to_string()
    }

    fn load_spec(&self, paths: &SetupPaths, s: &Settings) -> LoadSpec {
        LoadSpec {
            model_dir: paths.model_dir.clone(),
            personal_dir: paths.personal.as_ref().map(|p| p.dir.clone()),
            llm_url: if self.llama.running() { self.llama.url() } else { None },
            llm_adapter: self.llama.running() && self.llama.adapter(),
            threads: engine_threads(s),
            calibration: paths.calibration.clone(),
            calibration_marg: paths.calibration_marg.clone(),
            words: paths.words.clone(),
            correct: self.setup.correct_files().map(|f| (f.gate, f.vocab)),
        }
    }

    /// Starts what is needed to answer: set-up, then loading the engine. Nothing is done twice at once, and a failure waits.
    pub fn kick_ensure(&self) {
        if self.cfg.off || self.failure_standing().is_some() {
            return;
        }
        let epoch = {
            let mut g = self.lock();
            if g.ensuring || g.loaded.is_some() {
                return;
            }
            g.ensuring = true;
            g.epoch
        };
        let Some(me) = self.arc() else { return };
        self.handle.spawn(async move {
            me.ensure(epoch).await;
            me.lock().ensuring = false;
            me.changed();
        });
    }

    fn gone(&self, epoch: u64) -> bool {
        self.lock().epoch != epoch
    }

    async fn ensure(self: &Arc<Self>, epoch: u64) {
        if let Some(why) = self.setup.unsupported() {
            self.fail(&why);
            return;
        }
        // The small model: found, or fetched.
        let paths = match self.setup.ready() {
            Ok(p) => p,
            Err(first) => {
                let me = self.clone();
                let progress: Progress = Arc::new(move |d: String| {
                    me.lock().setting_up = Some(d);
                    me.changed();
                });
                self.lock().setting_up = Some("Getting ready".into());
                self.changed();
                let fut = self.setup.prepare(Prepare::Small, progress);
                let r = fut.await;
                self.lock().setting_up = None;
                if self.gone(epoch) {
                    return;
                }
                match r {
                    Err(e) => {
                        self.fail(&e);
                        return;
                    }
                    Ok(()) => match self.setup.ready() {
                        Ok(p) => p,
                        Err(why) => {
                            self.fail(&format!("{} ({})", why.0, first.0));
                            return;
                        }
                    },
                }
            }
        };
        // Memory found short is not asked about again for a while (a request comes with every keystroke).
        if self.lock().mem_short_until.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let me = self.clone();
        let free = tokio::task::spawn_blocking(move || me.memory.available()).await.ok().flatten().map(mb);
        if self.gone(epoch) {
            return;
        }
        if let Some(free) = free
            && free < WORKER_NEED_MB
        {
            let mut g = self.lock();
            g.short = Some((free, WORKER_NEED_MB));
            g.mem_short_until = Some(Instant::now() + self.cfg.timings.short_memory);
            return;
        }
        {
            let mut g = self.lock();
            g.short = None;
            g.loading = true;
        }
        self.changed();
        // The language model starts beside the engine: it is given to the engine when it is up (`set_llm`).
        self.kick_llm();
        let settings = self.lock().settings.clone();
        let spec = self.load_spec(&paths, &settings);
        let key = self.load_key(&paths, &settings);
        // What the engine is given now: the language model may come up while it loads, and is then given after (`sync_llm`).
        let given = spec.llm_url.clone();
        let rx = self.worker.load(spec);
        let result = tokio::time::timeout(self.cfg.timings.load, rx).await;
        self.lock().loading = false;
        if self.gone(epoch) {
            return;
        }
        match result {
            Ok(Ok(Ok(info))) => {
                {
                    let mut g = self.lock();
                    g.loaded = Some(LoadedKey { key, info });
                    g.failed_times = 0;
                    // The address the load carried, not the one there is now: one that came up during the load was never given, and
                    // `sync_llm` below gives it (it was missed, and the engine went on without the language model until it was let go).
                    g.llm_given = given;
                }
                log::line("the engine is loaded");
                self.kick_words();
                // (The language model may have come up, or gone, while it loaded.)
                self.sync_llm();
            }
            Ok(Ok(Err(e))) => self.fail(&format!("The language models could not be loaded: {e}")),
            Ok(Err(_)) => self.fail("The language models could not be loaded: the engine stopped"),
            Err(_) => {
                self.fail("The language models took too long to load");
                self.worker.unload();
            }
        }
    }

    /// The word list is fetched when it is published and not here (an install that has the model without it), once in a while; the engine
    /// loads it when it is there (`check_reload`: the load key names it). A failure is only logged: suggestions run without it.
    fn kick_words(self: &Arc<Self>) {
        if !self.setup.words_missing() {
            return;
        }
        {
            let mut g = self.lock();
            if g.words_tried.is_some_and(|t| t.elapsed() < WORDS_RETRY) {
                return;
            }
            g.words_tried = Some(Instant::now());
        }
        let me = self.clone();
        self.handle.spawn(async move {
            let progress: Progress = Arc::new(|_| {});
            match me.setup.prepare(Prepare::Words, progress).await {
                Ok(()) => {
                    log::line("the word list is downloaded");
                    me.check_reload();
                    me.changed();
                }
                Err(e) => log::line(&format!("the word list could not be downloaded: {e}")),
            }
        });
    }

    /// Lets go of the engine's models and starts over at the next request (a setting changed, or a new personal model is coming).
    pub fn unload_engine(&self) {
        {
            let mut g = self.lock();
            g.epoch += 1;
            g.loaded = None;
            g.loading = false;
            g.ensuring = false;
            g.llm_given = None;
        }
        self.worker.unload();
        self.changed();
    }

    /// The engine has what it should (the personal model, the threads): when it has not, it is loaded again, its old self answering
    /// until the new one is built.
    fn check_reload(&self) {
        let (key_now, s) = {
            let g = self.lock();
            match &g.loaded {
                Some(l) if !g.loading => (l.key.clone(), g.settings.clone()),
                _ => return,
            }
        };
        let Ok(paths) = self.setup.ready() else { return };
        if self.load_key(&paths, &s) == key_now {
            return;
        }
        {
            let mut g = self.lock();
            if g.loading {
                return;
            }
            g.loading = true;
        }
        let spec = self.load_spec(&paths, &s);
        let key = self.load_key(&paths, &s);
        let rx = self.worker.load(spec);
        let Some(me) = self.arc() else { return };
        let epoch = self.lock().epoch;
        self.handle.spawn(async move {
            let r = tokio::time::timeout(me.cfg.timings.load, rx).await;
            if me.gone(epoch) {
                return;
            }
            me.lock().loading = false;
            match r {
                Ok(Ok(Ok(info))) => {
                    me.lock().loaded = Some(LoadedKey { key, info });
                    me.sync_llm();
                    me.changed();
                }
                Ok(Ok(Err(e))) => {
                    me.fail(&format!("The language models could not be loaded: {e}"));
                    me.unload_engine();
                }
                _ => {
                    me.fail("The language models took too long to load");
                    me.unload_engine();
                }
            }
        });
    }

    // ---- the language model ------------------------------------------------------------------------------------------------

    fn llama_changed(&self) {
        self.changed();
        self.sync_llm();
    }

    /// Tells the engine the language model's address when it differs from the one it has.
    fn sync_llm(&self) {
        let url = if self.llama.running() { self.llama.url() } else { None };
        {
            let mut g = self.lock();
            if g.loaded.is_none() || g.llm_given == url {
                return;
            }
            g.llm_given = url.clone();
        }
        let adapter = url.is_some() && self.llama.adapter();
        self.worker.set_llm_adapter(url, adapter);
    }

    /// Starts the language model's server in the background when the settings and the memory allow.
    pub fn kick_llm(&self) {
        let epoch = {
            let mut g = self.lock();
            if g.llm_starting
                || g.settings.llm == LlmMode::Off
                || self.llama.running()
                || self.llama.is_starting()
                || self.setup.llm_absent().is_some()
            {
                return;
            }
            g.llm_starting = true;
            g.llm_tried = Some(Instant::now());
            g.llm_epoch
        };
        let Some(me) = self.arc() else { return };
        self.handle.spawn(async move {
            me.start_llm(epoch).await;
            let mut g = me.lock();
            if g.llm_epoch == epoch {
                g.llm_starting = false;
            }
        });
    }

    async fn start_llm(self: &Arc<Self>, epoch: u64) {
        let gone = || self.lock().llm_epoch != epoch;
        let s = self.lock().settings.clone();
        if s.llm == LlmMode::Off {
            return;
        }
        if let Some(why) = self.setup.llm_unsupported() {
            self.llama.note(LlmStatus::with(LlmState::Failed, why));
            return;
        }
        if s.llm == LlmMode::Auto {
            let me = self.clone();
            let (total, free) =
                tokio::task::spawn_blocking(move || (me.total_mb(), me.memory.available().map(mb))).await.unwrap_or((None, None));
            if gone() {
                return;
            }
            if let Some(t) = total
                && t < LLM_TOTAL_MB
            {
                self.llama.note(LlmStatus {
                    total_mb: Some(t),
                    need_mb: Some(8192),
                    ..LlmStatus::with(
                        LlmState::Memory,
                        format!("This computer has {} GB of memory; the language model needs at least 8 GB", gb(t)),
                    )
                });
                return;
            }
            if let Some(f) = free
                && f < LLM_NEED_MB
            {
                self.llama.note(LlmStatus {
                    free_mb: Some(f),
                    need_mb: Some(LLM_NEED_MB),
                    ..LlmStatus::with(
                        LlmState::Memory,
                        format!("Only {} GB of memory is free now; the language model needs {} GB. Suggestions use the small model alone until then", gb(f), gb(LLM_NEED_MB)),
                    )
                });
                return;
            }
        }
        if !self.prepare_llm(s.quant).await || gone() {
            return;
        }
        let Some(files) = self.setup.llm_files(s.quant) else { return };
        if gone() {
            return;
        }
        self.fetch_correct_files().await;
        if gone() {
            return;
        }
        let url = self
            .llama
            .start(StartOptions {
                binary: files.binary,
                gguf: files.gguf,
                threads: llm_threads(&s),
                adapter: self.setup.correct_files().map(|f| f.adapter),
            })
            .await;
        if url.is_some() && !gone() {
            self.sync_llm();
        }
    }

    /// The sentence-correction files (the adapter, the gate and its word list) are fetched when they are published and not here, before the
    /// language model starts with them; tried again after a while, not at every start. A failure is only logged: suggestions do not need them.
    async fn fetch_correct_files(self: &Arc<Self>) {
        if !self.setup.correct_missing() {
            return;
        }
        {
            let mut g = self.lock();
            if g.correct_tried.is_some_and(|t| t.elapsed() < WORDS_RETRY) {
                return;
            }
            g.correct_tried = Some(Instant::now());
        }
        let llama = self.llama.clone();
        let say: Progress = Arc::new(move |d: String| llama.note(LlmStatus::with(LlmState::Starting, d)));
        match self.setup.prepare(Prepare::Correct, say).await {
            Ok(()) => log::line("the sentence-correction model is downloaded"),
            Err(e) => log::line(&format!("the sentence-correction model could not be downloaded: {e}")),
        }
    }

    /// llama.cpp and the language model's file: fetched when missing, and not tried again for ten minutes after a failure, twice
    /// as long after each failure in a row; the failure is in the language model's state.
    async fn prepare_llm(self: &Arc<Self>, quant: Quant) -> bool {
        if self.setup.llm_files(quant).is_some() {
            return true;
        }
        {
            let g = self.lock();
            if let Some((at, n)) = g.llm_prep_failed.get(&quant)
                && at.elapsed() < retry_after_with(self.cfg.timings.retry_base, self.cfg.timings.retry_max, *n)
            {
                return false;
            }
        }
        let llama = self.llama.clone();
        let say: Progress = Arc::new(move |d: String| llama.note(LlmStatus::with(LlmState::Starting, d)));
        let r = self.setup.prepare(Prepare::Llm(quant), say).await;
        match r {
            Ok(()) => {
                self.lock().llm_prep_failed.remove(&quant);
                // Downloaded: it is not starting until a request starts it.
                if self.llama.status().state == LlmState::Starting && !self.llama.is_starting() {
                    self.llama.reset();
                }
                self.setup.llm_files(quant).is_some()
            }
            Err(e) => {
                {
                    let mut g = self.lock();
                    let n = g.llm_prep_failed.get(&quant).map_or(0, |x| x.1) + 1;
                    g.llm_prep_failed.insert(quant, (Instant::now(), n));
                }
                self.llama.note(LlmStatus::with(LlmState::Failed, e));
                false
            }
        }
    }

    // ---- requests ----------------------------------------------------------------------------------------------------------

    /// Dispatches a request of a connection. A suggestion may take a while; the others answer at once.
    pub async fn handle(self: &Arc<Self>, conn: ConnId, id: &Id, req: Request) -> Reply {
        let Some(who) = self.lock().conns.get(&conn).map(|c| c.who.clone()) else {
            return Reply::err(WireError::new(code::FAILED, "the connection has ended"));
        };
        {
            let g = self.lock();
            if g.replaced && !matches!(req, Request::Info) {
                return Reply::err(WireError::new(code::REPLACED, "this host is being replaced; connect again"));
            }
        }
        match req {
            Request::Hello(_) => Reply::err(WireError::bad("hello was said already")),
            Request::Warm => {
                self.box_seen(&who);
                self.warm();
                Reply::ok(self.state_json(&who))
            }
            Request::Retry => {
                self.retry();
                Reply::ok(self.state_json(&who))
            }
            Request::Suggest(r) => self.suggest(conn, id, &who, *r).await,
            Request::Correct(r) => self.correct(conn, id, &who, *r).await,
            Request::Cancel { target } => {
                let job = self.lock().conns.get(&conn).and_then(|c| c.inflight.get(&id_key(&target)).copied());
                if let Some(j) = job {
                    self.worker.cancel(j);
                }
                Reply::done()
            }
            Request::Session(feed) => {
                if !self.cfg.off && !feed.texts.is_empty() {
                    let own = feed.own.filter(|o| o.len() == feed.texts.len());
                    self.worker.session(session_name(&who, &feed.session), feed.texts, own);
                }
                Reply::done()
            }
            Request::State => {
                self.resume_setup();
                Reply::ok(self.state_json(&who))
            }
            Request::Set { settings } => match self.configure(&settings) {
                Ok(()) => Reply::ok(self.state_json(&who)),
                Err(e) => Reply::err(e),
            },
            Request::Watch { events } => {
                let mut want = HashSet::new();
                for e in events {
                    if EVENTS.contains(&e.as_str()) {
                        want.insert(e);
                    } else {
                        return Reply::err(WireError::bad(format!("events: not one of {}", EVENTS.join(", "))));
                    }
                }
                let new_claims = {
                    let mut g = self.lock();
                    let Some(c) = g.conns.get_mut(&conn) else { return Reply::done() };
                    let new = want.contains("claims") && !c.watch.contains("claims");
                    c.watch = want;
                    new
                };
                if new_claims {
                    // The claims of everyone now, to this one: there is no request to ask for them.
                    let (line, h) = {
                        let g = self.lock();
                        (Event::Claims(Service::all_claims(&g)).to_line(), g.conns.get(&conn).map(|c| c.handle.clone()))
                    };
                    if let Some(h) = h {
                        h.send(line);
                    }
                }
                Reply::done()
            }
            Request::Usage(r) => {
                let (usage, thresholds) = self.store.add_usage(&who, &r);
                // The counts are in the status: whoever watches it (the app's settings and tray, which show them) hears of them.
                self.changed();
                Reply::ok(json!({ "usage": usage, "thresholds": thresholds }))
            }
            Request::UsageReset => {
                self.store.reset_usage(&who);
                self.changed();
                Reply::ok(self.state_json(&who))
            }
            Request::Keep { word } => match clean_word(&word) {
                Some(w) => {
                    let n = self.store.keep(&w);
                    Reply::ok(json!({ "kept": n }))
                }
                None => Reply::err(WireError::bad("word: one word (letters and apostrophes, at most 64)")),
            },
            Request::KeptForget => {
                self.store.forget_kept();
                self.changed();
                Reply::ok(self.state_json(&who))
            }
            Request::Learn { action } => match self.learn.learn(action) {
                Ok(()) => {
                    self.changed();
                    Reply::ok(self.state_json(&who))
                }
                Err(why) => Reply::err(WireError::cannot(why)),
            },
            Request::Provide(p) => {
                self.learn.provide(conn, &who, p);
                Reply::done()
            }
            Request::Texts(t) => {
                self.learn.texts(conn, t);
                Reply::done()
            }
            Request::Claim { apps } => {
                {
                    let mut g = self.lock();
                    if let Some(c) = g.conns.get_mut(&conn) {
                        c.claims = apps;
                    }
                }
                self.send_claims();
                Reply::done()
            }
            Request::Adopt(a) => {
                let before = self.lock().settings.clone();
                match self.adopt.adopt(&who, &a) {
                    Ok(done) => {
                        // What was adopted may be settings (the store has them now) and a personal model (loaded when it is not the one in use).
                        let now = self.store.settings();
                        if now != before {
                            self.lock().settings = now.clone();
                            self.settings_applied(&before, &now);
                        }
                        self.check_reload();
                        self.changed();
                        Reply::ok(json!({ "adopted": done }))
                    }
                    Err(why) => Reply::err(WireError::cannot(why)),
                }
            }
            Request::Info => Reply::ok(self.info()),
            Request::Stop { if_alone } => {
                // `if_alone`: only when no other connection is open (the app that quits asks so: it must not end an engine that Hydor or
                // the command line is using). The host decides, so that two clients that ask at once cannot each think the other is there.
                if if_alone && self.lock().conns.len() > 1 {
                    log::line("stop asked, not alone");
                    return Reply::ok(json!({ "ok": true, "stopping": false }));
                }
                log::line("stop asked");
                let body = if if_alone { json!({ "ok": true, "stopping": true }) } else { json!({ "ok": true }) };
                Reply { body: Ok(body), end: Some(End::Stop) }
            }
            Request::Replace { engine } => self.replace(&engine),
        }
    }

    fn state_json(&self, who: &Who) -> Value {
        serde_json::to_value(self.state_for(who)).unwrap_or_default()
    }

    fn info(&self) -> Value {
        let g = self.lock();
        let mut clients: Vec<ClientInfo> = g
            .conns
            .values()
            .map(|c| ClientInfo {
                client: c.who.client.clone(),
                instance: c.who.instance.clone(),
                version: c.version.clone(),
                since: c.since,
            })
            .collect();
        clients.sort_by_key(|c| c.since);
        drop(g);
        let info = Info {
            pid: std::process::id(),
            engine: self.cfg.version.clone(),
            data: self.cfg.paths.data.display().to_string(),
            cache: self.cfg.paths.cache.display().to_string(),
            clients,
            worker_mb: crate::memory::own_rss_mb(),
            llama_pid: self.llama.pid(),
            log: self.cfg.paths.log.display().to_string(),
        };
        serde_json::to_value(info).unwrap_or_default()
    }

    /// `replace`: a client with a newer program asks the host to hand over. Not when it was started a moment ago (two clients with
    /// different programs would otherwise play ping-pong), and not when the client's program is not newer.
    fn replace(&self, engine: &str) -> Reply {
        if self.lock().started.elapsed() < self.cfg.timings.replace_min_age {
            return Reply::err(WireError::new(code::BUSY, "this host was started a moment ago"));
        }
        if version_cmp(engine, &self.cfg.version) != std::cmp::Ordering::Greater {
            return Reply::err(WireError::cannot(format!("this host is version {}, which is not older than {engine}", self.cfg.version)));
        }
        {
            let mut g = self.lock();
            if g.replaced || g.ending {
                return Reply::err(WireError::new(code::REPLACED, "this host is already handing over"));
            }
            g.replaced = true;
        }
        log::line(&format!("replace asked by a client with version {engine}"));
        Reply { body: Ok(json!({ "ok": true })), end: Some(End::Replaced) }
    }

    /// A box of a client that is neither the desktop app nor the command line is in use now.
    fn box_seen(&self, who: &Who) {
        if who.client != "desktop" && who.client != "cli" {
            self.lock().boxes_at = Some(Instant::now());
        }
    }

    /// The last 40 characters before the caret (`None` for no text).
    fn text_key(text: &str) -> Option<Vec<char>> {
        let mut last: Vec<char> = text.chars().rev().take(40).collect();
        if last.is_empty() {
            return None;
        }
        last.reverse();
        Some(last)
    }

    /// Whether two texts (each its last 40 characters) are the same text, or one is the other with up to `LAG` more letters typed: an
    /// input method hears of the text a key or two behind the box that is typed in, or ahead of it. Short texts have to be equal.
    fn same_text(x: &[char], y: &[char]) -> bool {
        const LAG: usize = 6;
        let tail_eq = |a: &[char], b: &[char]| {
            let l = a.len().min(b.len());
            l > 0 && a[a.len() - l..] == b[b.len() - l..] && (l >= 8 || a.len() == b.len())
        };
        (0..=LAG).any(|k| tail_eq(x, &y[..y.len().saturating_sub(k)]) || tail_eq(&x[..x.len().saturating_sub(k)], y))
    }

    /// Whether `ours`, the text of a box that the client could only put together from keys (it may begin in the middle of the box's text), is
    /// the end of `theirs`, another client's text of the same box (that client may be a letter or two ahead or behind). At least three letters.
    fn partial_of(ours: &[char], theirs: &[char]) -> bool {
        const LAG: usize = 6;
        let ends = |t: &[char], o: &[char]| o.iter().filter(|c| c.is_alphabetic()).count() >= 3 && t.ends_with(o);
        (0..=LAG).any(|k| ends(&theirs[..theirs.len().saturating_sub(k)], ours) || ends(theirs, &ours[..ours.len().saturating_sub(k)]))
    }

    /// Whether `who` asks about text that another client asked about a moment ago (`elsewhere`, for the desktop app only). A request of
    /// any other client is noted. The input method asks at the key, before a page's box has its (30 ms) pause: while a box of another
    /// client is in use, its request waits up to `elsewhere_wait` for that client's request about the same text, so that the box is
    /// known as the other client's before the input method has shown anything there (the first letters of a box included).
    ///
    /// A `partial` text (the input method in a box whose program tells it no text) matches another client's text when it is the end of it
    /// ([`Self::partial_of`]); the box's next requests within a second are `elsewhere` too, whatever their text.
    async fn elsewhere(&self, who: &Who, text: &str, partial: bool, tab: Option<&str>) -> bool {
        let Some(key) = Self::text_key(text) else { return false };
        let window = self.cfg.timings.elsewhere;
        let seen = |g: &mut Inner| {
            let now = Instant::now();
            while g.recent.front().is_some_and(|(_, _, t)| now.duration_since(*t) > window) {
                g.recent.pop_front();
            }
            g.partial_tabs.retain(|_, t| now.duration_since(*t) <= Duration::from_secs(1));
            let found = g.recent.iter().any(|(x, w, t)| {
                w.client != "desktop"
                    && now.duration_since(*t) <= window
                    && if partial { Self::partial_of(&key, x) } else { Self::same_text(x, &key) }
            });
            if partial && let Some(tab) = tab {
                if found {
                    g.partial_tabs.insert(tab.to_string(), now);
                } else if g.partial_tabs.contains_key(tab) {
                    g.partial_tabs.insert(tab.to_string(), now);
                    return true;
                }
            }
            found
        };
        if who.client != "desktop" {
            self.box_seen(who);
            let mut g = self.lock();
            g.recent.push_back((key, who.clone(), Instant::now()));
            return false;
        }
        let (found, active) = {
            let mut g = self.lock();
            (seen(&mut g), g.boxes_at.is_some_and(|t| t.elapsed() < self.cfg.timings.box_active))
        };
        if found {
            return true;
        }
        let wait = self.cfg.timings.elsewhere_wait;
        if !active || wait.is_zero() {
            return false;
        }
        let deadline = Instant::now() + wait;
        while Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
            if seen(&mut self.lock()) {
                return true;
            }
        }
        false
    }

    /// Why a request gets no answer now, when the engine is not loaded: and starts what is needed.
    fn why_not_now(&self) -> &'static str {
        self.kick_ensure();
        let g = self.lock();
        let t = &self.cfg.timings;
        if g.failure.as_ref().is_some_and(|f| f.at.elapsed() < retry_after_with(t.retry_base, t.retry_max, g.failed_times)) {
            "failed"
        } else if g.short.is_some() && g.mem_short_until.is_some_and(|u| Instant::now() < u) {
            "memory"
        } else {
            "starting"
        }
    }

    /// Try again now (the person asked): the failures that stand are forgotten (the set-up's, the crashes, the language model's download and
    /// start, the words and the sentence-correction files) and set-up, or the language model, starts at once. A download goes on from the
    /// part that is there. Nothing happens while set-up is under way already: it is the same work.
    fn retry(&self) {
        if self.cfg.off {
            return;
        }
        {
            let mut g = self.lock();
            g.failure = None;
            g.failed_times = 0;
            g.crashes.clear();
            g.llm_prep_failed.clear();
            g.llm_tried = None;
            g.words_tried = None;
            g.correct_tried = None;
        }
        self.llama.forget_failure();
        log::line("tried again at a request");
        self.mark_used();
        if self.lock().loaded.is_some() {
            self.maybe_start_llm(false);
        } else {
            self.kick_ensure();
        }
        self.changed();
    }

    fn warm(&self) {
        if self.cfg.off {
            return;
        }
        self.mark_used();
        self.learn.requested();
        if self.lock().loaded.is_some() {
            self.worker.touch();
            self.llama.touch();
            self.maybe_start_llm(false);
            self.check_reload();
        } else {
            self.kick_ensure();
        }
    }

    fn maybe_start_llm(&self, throttled: bool) {
        let (off, tried) = {
            let g = self.lock();
            (g.settings.llm == LlmMode::Off, g.llm_tried)
        };
        if off || self.llama.running() || self.llama.is_starting() {
            return;
        }
        if throttled && tried.is_some_and(|t| t.elapsed() < self.cfg.timings.llm_retry) {
            return;
        }
        self.kick_llm();
    }

    async fn suggest(self: &Arc<Self>, conn: ConnId, id: &Id, who: &Who, mut req: SuggestRequest) -> Reply {
        let none = |why: &str| Reply::ok(json!({ "none": why }));
        if self.cfg.off {
            return none("off");
        }
        self.mark_used();
        self.learn.requested();
        if self.elsewhere(who, &req.text, req.partial, req.tab.as_deref()).await {
            return none("elsewhere");
        }
        if self.lock().loaded.is_none() {
            return none(self.why_not_now());
        }
        self.worker.touch();
        self.llama.touch();
        self.maybe_start_llm(true);
        self.check_reload();
        // The host's part: the thresholds fitted for this client, and the session under a name of the client's own.
        req.theta = req.precision.and_then(|p| self.store.theta(who, p));
        if let Some(s) = &req.session {
            req.session = Some(session_name(who, s));
        }
        let tab = req.tab.as_ref().map(|t| format!("{}\0{}\0{t}", who.client, who.instance));
        let t0 = Instant::now();
        let (job, rx) = self.worker.submit(req, tab);
        let key = id_key(id);
        let (closed, _) = {
            let mut g = self.lock();
            match g.conns.get_mut(&conn) {
                Some(c) => {
                    c.inflight.insert(key.clone(), job);
                    (false, ())
                }
                None => (true, ()),
            }
        };
        if closed {
            self.worker.cancel(job);
            return none("dropped");
        }
        let result = rx.await.unwrap_or(JobResult::Dropped);
        if let Some(c) = self.lock().conns.get_mut(&conn) {
            c.inflight.remove(&key);
        }
        match result {
            JobResult::Answer(a) => {
                let ms = t0.elapsed().as_millis() as u64;
                {
                    let mut g = self.lock();
                    g.requests += 1;
                    g.times.push_back(ms);
                    if g.times.len() > 200 {
                        g.times.pop_front();
                    }
                }
                let a = self.checked(*a);
                Reply::ok(serde_json::to_value(a).unwrap_or_default())
            }
            JobResult::Dropped | JobResult::Busy | JobResult::Correction(_) => none("dropped"),
            JobResult::NoLanguageModel | JobResult::Failed(_) => none("failed"),
        }
    }

    /// `correct`: a sentence the person has just finished, fixed or improved (docs/protocol.md, "Whole sentences"). Corrections go after
    /// every suggestion in the engine's queue, and give way to them.
    async fn correct(self: &Arc<Self>, conn: ConnId, id: &Id, who: &Who, req: CorrectRequest) -> Reply {
        let none = |why: &str| Reply::ok(json!({ "none": why }));
        if self.cfg.off {
            return none("off");
        }
        if req.text.trim().is_empty() {
            return none("nothing to fix");
        }
        self.mark_used();
        self.learn.requested();
        if self.lock().loaded.is_none() {
            return none(self.why_not_now());
        }
        self.worker.touch();
        self.llama.touch();
        self.maybe_start_llm(true);
        self.check_reload();
        let tab = req.tab.as_ref().map(|t| format!("{}\0{}\0{t}", who.client, who.instance));
        let (job, rx) = self.worker.submit_correct(req, tab);
        let key = id_key(id);
        let closed = match self.lock().conns.get_mut(&conn) {
            Some(c) => {
                c.inflight.insert(key.clone(), job);
                false
            }
            None => true,
        };
        if closed {
            self.worker.cancel(job);
            return none("dropped");
        }
        let result = rx.await.unwrap_or(JobResult::Dropped);
        if let Some(c) = self.lock().conns.get_mut(&conn) {
            c.inflight.remove(&key);
        }
        match result {
            JobResult::Correction(c) if c.edits.is_empty() => none("nothing to fix"),
            JobResult::Correction(c) => Reply::ok(serde_json::to_value(*c).unwrap_or_default()),
            JobResult::Busy => none("busy"),
            JobResult::NoLanguageModel => none(if self.llama.is_starting() { "starting" } else { "no language model" }),
            JobResult::Dropped | JobResult::Answer(_) => none("dropped"),
            JobResult::Failed(_) => none("failed"),
        }
    }

    /// The engine's answer, with a fix that is not whole or that the person kept as typed taken out.
    fn checked(&self, mut a: Answer) -> Answer {
        if let Some(f) = &a.fix {
            let text = |v: &str| !v.is_empty() && v.chars().count() <= 64;
            let ok = text(&f.typed) && text(&f.word) && f.typed != f.word && (0.0..=1.0).contains(&f.conf) && !self.store.is_kept(&f.typed);
            if !ok {
                a.fix = None;
            }
        }
        a
    }

    // ---- settings ----------------------------------------------------------------------------------------------------------

    fn configure(&self, patch: &Value) -> Result<(), WireError> {
        let before = self.lock().settings.clone();
        let next = before.merged(patch).map_err(WireError::bad)?;
        if next == before {
            return Ok(());
        }
        self.store.save_settings(&next).map_err(|e| WireError::new(code::FAILED, format!("the settings could not be kept: {e}")))?;
        self.lock().settings = next.clone();
        self.settings_applied(&before, &next);
        Ok(())
    }

    /// What a change of the settings (already kept) does: learning hears of it, the language model starts again, the engine loads again.
    fn settings_applied(&self, before: &Settings, next: &Settings) {
        self.learn.settings_changed(before, next);
        if next.mirror != before.mirror {
            // The next download comes from there; what failed before is tried again at once, from where it stopped.
            self.setup.set_mirror(&next.mirror);
            let failing = {
                let g = self.lock();
                g.failure.is_some() || !g.llm_prep_failed.is_empty()
            };
            if failing {
                self.retry();
            }
        }
        if next.threads != before.threads {
            self.llm_gen_bump();
            self.llama.stop(None, LlmState::Off);
            self.unload_engine();
        } else if next.llm != before.llm || next.quant != before.quant {
            self.llm_gen_bump();
            self.llama.stop(if next.llm == LlmMode::Off { Some("Turned off in the settings") } else { None }, LlmState::Off);
            {
                let mut g = self.lock();
                g.llm_tried = None;
                g.llm_prep_failed.clear();
            }
            if next.llm != LlmMode::Off && self.lock().loaded.is_some() {
                self.kick_llm();
            }
        }
        self.changed();
    }

    fn llm_gen_bump(&self) {
        let mut g = self.lock();
        g.llm_epoch += 1;
        g.llm_starting = false;
    }

    // ---- ending ------------------------------------------------------------------------------------------------------------

    /// Starts the end: the first reason stands.
    pub fn begin_end(&self, why: End) {
        {
            let mut g = self.lock();
            if g.ending {
                return;
            }
            g.ending = true;
        }
        self.end.send_replace(Some(why));
    }

    /// Everything stops: what decodes is finished (up to `grace`), the processes end, learning runs save their place.
    pub async fn shutdown(self: &Arc<Self>, grace: Duration) {
        let w = Arc::clone(self);
        let _ = tokio::task::spawn_blocking(move || w.worker.drain_blocking(grace)).await;
        self.llm_gen_bump();
        self.lock().epoch += 1;
        self.llama.kill_now();
        self.learn.stop();
        self.procs.kill_all();
        let w = Arc::clone(self);
        let _ = tokio::task::spawn_blocking(move || w.worker.shutdown(Duration::from_secs(2))).await;
    }

    /// Closes every connection once what was queued for it is written.
    pub fn close_all(&self) {
        let hs: Vec<ConnHandle> = self.lock().conns.values().map(|c| c.handle.clone()).collect();
        for h in hs {
            h.close_after_flush();
        }
    }

    /// How long this host has lived.
    pub fn age(&self) -> Duration {
        self.lock().started.elapsed()
    }

    pub fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    pub fn is_loaded(&self) -> bool {
        self.lock().loaded.is_some()
    }
}

fn session_name(who: &Who, session: &str) -> String {
    format!("{}:{}:{session}", who.client, who.instance)
}

/// What learning runs call.
struct Hooks(Weak<Service>);

impl LearnHooks for Hooks {
    fn send_texts(&self, conn: u64, event: TextsEvent) -> bool {
        let Some(s) = self.0.upgrade() else { return false };
        let h = s.lock().conns.get(&conn).map(|c| c.handle.clone());
        match h {
            Some(h) => {
                h.send(Event::Texts(event).to_line());
                true
            }
            None => false,
        }
    }
    fn changed(&self) {
        if let Some(s) = self.0.upgrade() {
            s.changed();
        }
    }
    fn unload_models(&self) {
        if let Some(s) = self.0.upgrade() {
            s.unload_engine();
        }
    }
    fn personal_changed(&self) {
        if let Some(s) = self.0.upgrade() {
            s.check_reload();
            s.changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_double_up_to_a_day() {
        let m = |n| retry_after(n).as_secs() / 60;
        assert_eq!((m(0), m(1), m(2), m(3), m(4)), (10, 10, 20, 40, 80));
        // 10 min doubled seven times is 21 hours; the eighth doubling passes a day.
        assert_eq!(retry_after(8).as_secs() / 60, 1280);
        assert_eq!(retry_after(9), Duration::from_secs(24 * 3600));
        assert_eq!(retry_after(500), Duration::from_secs(24 * 3600));
    }

    #[test]
    fn words_are_cleaned() {
        assert_eq!(clean_word("  Don't "), Some("don't".into()));
        assert_eq!(clean_word("Ελληνικά"), Some("ελληνικά".into()));
        for bad in ["", "two words", "a1", "x".repeat(65).as_str(), "a-b"] {
            assert_eq!(clean_word(bad), None, "{bad}");
        }
    }

    #[test]
    fn timings_from_a_spec() {
        let mut t = Timings::default();
        t.apply("idle_exit=1500, replace_min_age=0,queue=20,bogus=1,decode=x");
        assert_eq!((t.idle_exit.as_millis(), t.replace_min_age.as_millis(), t.worker.queue.as_millis()), (1500, 0, 20));
        assert_eq!(t.worker.decode.as_secs(), 10);
    }
}
