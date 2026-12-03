//! The learner: the schedule, the providers of texts, pause, resume, stop and forget, and the status. One run at a time, on a thread
//! of its own (`run.rs` is the run). A port of the learning parts of Hydor's server/suggest/service.ts and train.ts.
//!
//! Nothing here blocks the caller for long: the calls take a lock, change a little and return; everything slow (reading the
//! texts, setting Python up, the trainer itself) is on the run's thread, and the schedule's check is on one of its own.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use grayling_protocol::messages::*;

use crate::clock::{Clock, SystemClock};
use crate::gpu::{Arch, GpuEnv, Platform, Smi};
use crate::personal::{Layout, forget_personal, personal_state, recover_personal};
use crate::state::StateFile;
use crate::traits::{Cancel, Hooks, Pythons, Settings};

/// How long things take. `Timings::default()` is what the program runs on; tests shorten them.
#[derive(Debug, Clone)]
pub struct Timings {
    /// Nothing typed for this long before a scheduled run starts.
    pub quiet: Duration,
    pub check_first: Duration,
    pub check_every: Duration,
    /// The gap between runs: about a day (a computer that is off at night too), a week.
    pub gap_nightly: Duration,
    pub gap_weekly: Duration,
    /// A client seen with texts this recently is waited for before a scheduled run.
    pub known_for: Duration,
    pub min_free_mb: u64,
    /// A provider has this long to write its texts.
    pub texts_wait: Duration,
    /// train.py has this long to leave after SIGTERM before it is killed: it saves its resume state at the end of the step it is
    /// in, which on a busy computer takes tens of seconds, so a pause waits for that (it keeps the work), a stop does not need to.
    pub grace_stop: Duration,
    pub grace_pause: Duration,
    /// A run waits for a leftover one of an earlier host, looking this often.
    pub leftover_poll: Duration,
    /// Between two looks at a card that is shared with a model server.
    pub gpu_look_gap: Duration,
    /// How often the run looks at its trainer.
    pub poll: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Timings {
            quiet: Duration::from_secs(10 * 60),
            check_first: Duration::from_secs(60),
            check_every: Duration::from_secs(10 * 60),
            gap_nightly: Duration::from_secs(20 * 3600),
            gap_weekly: Duration::from_secs(164 * 3600),
            known_for: Duration::from_secs(14 * 24 * 3600),
            // The trainer's own peak is about 2.0 GB (bf16) to 2.25 GB (float32); at 2 GB a float32 run was killed (evals/learn-0.1.8).
            min_free_mb: 3072,
            texts_wait: Duration::from_secs(10 * 60),
            grace_stop: Duration::from_secs(5),
            grace_pause: Duration::from_secs(3 * 60),
            leftover_poll: Duration::from_secs(2),
            gpu_look_gap: Duration::from_secs(1),
            poll: Duration::from_millis(20),
        }
    }
}

/// What a learner is made of besides its hooks.
#[derive(Clone)]
pub struct Config {
    pub layout: Layout,
    pub timings: Timings,
    /// The computer's cores (for the default number of threads).
    pub cpus: usize,
    pub platform: Platform,
    pub arch: Arch,
    pub gpu_env: GpuEnv,
    /// nvidia-smi's answers, for a test (by default it is run).
    pub smi: Option<Arc<Smi>>,
    pub clock: Arc<dyn Clock>,
    /// How much of the person's own text a run learns from, newest first (`--max-tokens`); `MAX_OWN_TOKENS` unless a test bounds it.
    pub max_own_tokens: u64,
}

impl Config {
    /// This computer and the process's environment.
    pub fn here(data: impl Into<std::path::PathBuf>) -> Config {
        Config {
            layout: Layout::new(data),
            timings: Timings::default(),
            cpus: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2),
            platform: Platform::current(),
            arch: Arch::current(),
            gpu_env: GpuEnv::from_process(),
            smi: None,
            clock: Arc::new(SystemClock),
            max_own_tokens: crate::run::MAX_OWN_TOKENS,
        }
    }
}

/// A client that offers its texts: its name and the instance.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Provider {
    pub client: String,
    pub instance: String,
}

impl Provider {
    pub fn new(client: &str, instance: &str) -> Provider {
        Provider { client: client.into(), instance: instance.into() }
    }
    /// For a message to the person: `hydor` is Hydor.
    pub fn name(&self) -> String {
        let mut c = self.client.chars();
        match c.next() {
            Some(f) => f.to_uppercase().chain(c).collect(),
            None => String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Halt {
    /// What it learned so far is dropped.
    Stop,
    /// It goes on from its resume state.
    Pause,
    /// The host ends: the run saves its place and is left to end.
    Shutdown,
}

pub(crate) struct ConnInfo {
    pub provider: Provider,
    pub typed_at: u64,
}

pub(crate) struct Pending {
    pub conn: u64,
    pub name: String,
    pub reply: Option<Result<TextsReply, String>>,
}

pub(crate) struct Core {
    /// The run's own state (what `training` says while it runs).
    pub status: TrainingStatus,
    pub running: bool,
    /// A resume asked for while the paused run was still ending: the run goes round again.
    pub restart: bool,
    pub halted: Option<Halt>,
    /// When the trainer is killed if it has not left by then.
    pub kill_at: Option<Instant>,
    pub cancel: Cancel,
    pub pid: Option<u32>,
    pub clean_after: bool,
    pub ending: bool,
    pub conns: BTreeMap<u64, ConnInfo>,
    pub pending: BTreeMap<String, Pending>,
    pub seq: u64,
}

pub(crate) struct Inner {
    pub cfg: Config,
    pub hooks: Arc<dyn Hooks>,
    pub pythons: Arc<dyn Pythons>,
    pub store: StateFile,
    pub core: Mutex<Core>,
    pub cv: Condvar,
    /// The host's own clock of requests, when it has none to give through the hooks.
    pub request_clock: Arc<AtomicU64>,
}

#[derive(Clone)]
pub struct Learner {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) fn plural(n: u64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

impl Inner {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn now(&self) -> u64 {
        self.cfg.clock.now_ms()
    }

    pub(crate) fn changed(&self) {
        self.hooks.changed();
    }

    pub(crate) fn set_status(&self, f: impl FnOnce(&mut TrainingStatus)) {
        f(&mut self.lock().status);
        self.changed();
    }

    pub(crate) fn halted(&self) -> Option<Halt> {
        self.lock().halted
    }

    pub(crate) fn stopping(&self) -> bool {
        self.halted().is_some()
    }

    /// The run is being stopped (not paused).
    pub(crate) fn dropped(&self) -> bool {
        self.halted() == Some(Halt::Stop)
    }

    /// Ends the run on purpose; a stop wins over a pause.
    pub(crate) fn halt(&self, kind: Halt) {
        {
            let mut c = self.lock();
            match kind {
                Halt::Stop => c.halted = Some(Halt::Stop),
                _ => drop(c.halted.get_or_insert(kind)),
            }
            let grace = match c.halted {
                Some(Halt::Stop) => Some(self.cfg.timings.grace_stop),
                Some(Halt::Pause) => Some(self.cfg.timings.grace_pause),
                _ => None,
            };
            if let Some(g) = grace {
                let at = Instant::now() + g;
                c.kill_at = Some(c.kill_at.map_or(at, |k| k.min(at)));
            }
            c.cancel.cancel();
        }
        self.cv.notify_all();
    }

    fn gap(&self, s: &Settings) -> Option<u64> {
        match s.schedule {
            Schedule::Nightly => Some(self.cfg.timings.gap_nightly.as_millis() as u64),
            Schedule::Weekly => Some(self.cfg.timings.gap_weekly.as_millis() as u64),
            Schedule::Manual => None,
        }
    }

    pub(crate) fn trained_at(&self) -> u64 {
        personal_state(&self.cfg.layout.personal()).map(|s| s.trained_at).unwrap_or(0)
    }

    fn last_attempt(&self) -> u64 {
        self.store.attempt().max(self.trained_at())
    }

    /// When the schedule says the next run may start (ms): the gap since the last run. None when nothing is promised: learning is
    /// off or manual, word suggestions were never used, the small model is not set up, or a run is paused (it is held until the
    /// person resumes it).
    pub(crate) fn due_at(&self) -> Option<u64> {
        let s = self.hooks.settings();
        let gap = self.gap(&s)?;
        if !s.personalise || self.hooks.used_at().is_none() || self.hooks.release().is_err() || self.store.paused().is_some() {
            return None;
        }
        Some(self.last_attempt() + gap)
    }

    /// The same for the page: never in the past (a run not yet made waits only for a quiet moment).
    fn next_at(&self, now: u64) -> Option<u64> {
        self.due_at().map(|d| d.max(now))
    }

    /// When the person last wrote or asked: the latest of every provider's and the host's own.
    fn last_typed(&self) -> u64 {
        let typed = self.lock().conns.values().map(|c| c.typed_at).max().unwrap_or(0);
        typed.max(self.hooks.last_request_at()).max(self.request_clock.load(Ordering::SeqCst))
    }

    /// Whether the schedule says it is time: the gap since the last run, and no writing for a while.
    pub(crate) fn train_due(&self, now: u64) -> bool {
        match self.due_at() {
            Some(due) if now >= due => now.saturating_sub(self.last_typed()) >= self.cfg.timings.quiet.as_millis() as u64,
            _ => false,
        }
    }

    /// The first client seen with texts in the last 14 days that is not connected now (its name for the person), if any.
    pub(crate) fn missing_provider(&self, now: u64) -> Option<String> {
        let known = self.store.get().providers;
        let c = self.lock();
        let window = self.cfg.timings.known_for.as_millis() as u64;
        known
            .iter()
            .filter(|s| now.saturating_sub(s.at) <= window)
            .find(|s| !c.conns.values().any(|k| k.provider.client == s.client && k.provider.instance == s.instance))
            .map(|s| Provider::new(&s.client, &s.instance).name())
    }

    /// The scheduled check: personalise when it is due and the computer has the memory and every client with texts is here.
    pub(crate) fn check(self: &Arc<Self>, now: u64) -> bool {
        let s = self.hooks.settings();
        if !s.personalise || self.lock().running || !self.train_due(now) || self.hooks.release().is_err() {
            return false;
        }
        if self.hooks.leftover_training() {
            return false;
        }
        if self.hooks.memory_available().is_some_and(|b| b / (1024 * 1024) < self.cfg.timings.min_free_mb) {
            return false;
        }
        if self.missing_provider(now).is_some() {
            return false;
        }
        // The clients that are connected were seen now.
        let live: Vec<Provider> = self.lock().conns.values().map(|c| c.provider.clone()).collect();
        for p in live {
            self.store.saw(&p.client, &p.instance, now);
        }
        self.begin(false)
    }

    /// Starts a run on a thread of its own. A run that is still ending takes `resume` as a reason to go round again.
    pub(crate) fn begin(self: &Arc<Self>, resume: bool) -> bool {
        {
            let mut c = self.lock();
            if c.ending {
                return false;
            }
            if c.running {
                if resume {
                    c.restart = true;
                }
                return false;
            }
            c.running = true;
            c.restart = false;
            c.halted = None;
            c.kill_at = None;
            c.cancel = Cancel::new();
            c.clean_after = false;
            c.status = TrainingStatus {
                state: TrainState::Running,
                started_at: Some(self.now()),
                detail: Some("Reading what you wrote".into()),
                ..TrainingStatus::idle()
            };
        }
        self.changed();
        let me = Arc::clone(self);
        let spawned = std::thread::Builder::new().name("grayling-learn-run".into()).spawn(move || me.run_loop());
        if spawned.is_err() {
            let mut c = self.lock();
            c.running = false;
            c.status = TrainingStatus {
                state: TrainState::Failed,
                detail: Some("A thread for learning could not be started".into()),
                ..TrainingStatus::idle()
            };
            drop(c);
            self.cv.notify_all();
            self.changed();
            return false;
        }
        true
    }

    /// Stops a run that is going and removes what it left (the texts, the resume state): learning is turned off, or it is stopped.
    pub(crate) fn stop_and_clean(&self) {
        self.halt(Halt::Stop);
        let mut c = self.lock();
        if c.running {
            c.clean_after = true;
        } else {
            let _ = std::fs::remove_dir_all(self.cfg.layout.work());
            c.status = TrainingStatus::idle();
            drop(c);
            self.changed();
        }
    }

    /// Waits until no run is going (at once when none is), at most `within`.
    pub(crate) fn settled(&self, within: Duration) -> bool {
        let end = Instant::now() + within;
        let mut c = self.lock();
        while c.running {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            c = self.cv.wait_timeout(c, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        true
    }

    pub(crate) fn status(&self) -> TrainingStatus {
        let now = self.now();
        let s = self.hooks.settings();
        let (t, stopping) = {
            let c = self.lock();
            (c.status.clone(), c.halted.is_some())
        };
        let last_at = Some(self.trained_at()).filter(|a| *a > 0);
        let last = self.store.last_device();
        // (Not while the run is on a card: the last run's reason is out of date.)
        let on_card = t.state == TrainState::Running && !stopping && t.device.as_ref().is_some_and(|d| d.kind != "cpu");
        let no_gpu = if s.train_gpu && !on_card {
            self.store.gpu_hold(now).map(|h| h.why).or_else(|| last.as_ref().and_then(|l| l.why.clone()))
        } else {
            None
        };
        // (A run that was paused may still be ending: it is already paused for the person.)
        if let Some(p) = self.store.paused().filter(|_| s.personalise) {
            return TrainingStatus {
                state: TrainState::Paused,
                progress: Some(TrainProgress { done: p.done, total: p.total }),
                last_at,
                device: last.map(|l| Device { kind: l.kind, name: l.name }),
                no_gpu,
                ..TrainingStatus::idle()
            };
        }
        // (One that is being stopped is no longer running for the person.)
        if t.state == TrainState::Running && !stopping {
            return TrainingStatus { last_at, no_gpu, ..t };
        }
        let next = self.next_at(now);
        let mut out = if t.state == TrainState::Failed {
            t
        } else {
            let mut o =
                TrainingStatus { state: if next.is_some() { TrainState::Waiting } else { TrainState::Idle }, ..TrainingStatus::idle() };
            if t.state == TrainState::Idle {
                o.detail = t.detail;
            }
            o
        };
        out.last_at = last_at;
        out.next = next;
        out.no_gpu = no_gpu;
        out
    }
}

impl Learner {
    pub fn new(cfg: Config, hooks: Arc<dyn Hooks>, pythons: Arc<dyn Pythons>) -> Learner {
        let store = StateFile::open(&cfg.layout.state_file());
        let inner = Inner {
            cfg,
            hooks,
            pythons,
            store,
            core: Mutex::new(Core {
                status: TrainingStatus::idle(),
                running: false,
                restart: false,
                halted: None,
                kill_at: None,
                cancel: Cancel::new(),
                pid: None,
                clean_after: false,
                ending: false,
                conns: BTreeMap::new(),
                pending: BTreeMap::new(),
                seq: 0,
            }),
            cv: Condvar::new(),
            request_clock: Arc::new(AtomicU64::new(0)),
        };
        Learner { inner: Arc::new(inner) }
    }

    /// The host's last request for a suggestion, when it does not give it through `Hooks::last_request_at`: it bumps this.
    pub fn request_clock(&self) -> Arc<AtomicU64> {
        self.inner.request_clock.clone()
    }

    /// Once, when the host is up: a swap that a crash cut short is finished or undone, the texts a crashed run left are removed
    /// (its resume state stays), and the schedule is watched.
    pub fn start(&self) {
        let l = &self.inner.cfg.layout;
        recover_personal(l);
        remove_leftover_texts(l);
        crate::scripts::remove_stale(&l.scripts_root());
        let me = Arc::clone(&self.inner);
        let _ = std::thread::Builder::new().name("grayling-learn-check".into()).spawn(move || me.check_loop());
    }

    pub fn training(&self) -> TrainingStatus {
        self.inner.status()
    }

    /// Whether a learning run is going (the host does not end while one is).
    pub fn active(&self) -> bool {
        self.inner.lock().running
    }

    /// Waits until no run is going.
    pub fn settled(&self, within: Duration) -> bool {
        self.inner.settled(within)
    }

    /// Whether the schedule says it is time to learn (the gap, the quiet and the clients that must be here are not all of it: see `check`).
    pub fn train_due(&self, now: u64) -> bool {
        self.inner.train_due(now)
    }

    /// The scheduled check, as of `now`: starts a run when it is due. Whether it did.
    pub fn check(&self, now: u64) -> bool {
        self.inner.check(now)
    }

    /// `now`, `pause`, `stop`, `forget`; an error is the reason it cannot.
    pub fn learn(&self, action: LearnAction) -> Result<(), String> {
        let i = &self.inner;
        match action {
            LearnAction::Now => {
                let s = i.hooks.settings();
                if !s.personalise {
                    return Err("Learning from what you write is turned off".into());
                }
                // Asked for, it still needs the memory a scheduled run waits for: a run that cannot finish would only push the computer
                // into swap.
                let need = i.cfg.timings.min_free_mb;
                if let Some(free) = i.hooks.memory_available().map(|b| b / (1024 * 1024))
                    && free < need
                {
                    return Err(format!(
                        "Learning needs about {:.0} GB of free memory, and {:.1} GB are free now: close some programs and try again",
                        need as f64 / 1024.0,
                        free as f64 / 1024.0
                    ));
                }
                // Texts of a client that is away would be missing from the run: the run waits for the person to open it.
                if let Some(name) = i.missing_provider(i.now()) {
                    return Err(format!("Open {name} first: its texts are learned from too"));
                }
                // A paused run is resumed: the pause ends, and the run goes on once the one that was paused has let go of its work folder.
                let resume = i.store.paused().is_some();
                if resume {
                    i.store.set_paused(None);
                }
                i.begin(resume);
                i.changed();
                Ok(())
            }
            LearnAction::Pause => {
                let progress = {
                    let c = i.lock();
                    if !c.running || c.halted.is_some() || i.store.paused().is_some() {
                        return Err("Nothing is being learned right now".into());
                    }
                    c.status.progress
                };
                i.store.set_paused(Some(crate::state::Paused {
                    at: i.now(),
                    done: progress.map_or(0, |p| p.done),
                    total: progress.map_or(0, |p| p.total),
                }));
                i.halt(Halt::Pause);
                i.changed();
                Ok(())
            }
            LearnAction::Stop => {
                if !i.lock().running && i.store.paused().is_none() {
                    return Err("Nothing is being learned right now".into());
                }
                i.stop_and_clean();
                i.store.set_paused(None);
                i.store.set_attempt(i.now());
                i.changed();
                Ok(())
            }
            LearnAction::Forget => {
                i.halt(Halt::Stop);
                i.store.set_paused(None);
                i.store.set_attempt(i.now());
                // The run that is going lets go of its folder first (it puts nothing in: it was stopped).
                let me = Arc::clone(i);
                let remove = move || {
                    me.settled(Duration::from_secs(60));
                    forget_personal(&me.cfg.layout);
                    me.hooks.personal_changed();
                    me.changed();
                };
                if i.lock().running {
                    let _ = std::thread::Builder::new().name("grayling-learn-forget".into()).spawn(remove);
                } else {
                    remove();
                }
                Ok(())
            }
        }
    }

    /// A client has texts to learn from (or no longer has).
    pub fn provide(&self, conn: u64, who: Provider, p: Provide) {
        let i = &self.inner;
        let now = i.now();
        {
            let mut c = i.lock();
            if p.on {
                let typed = c.conns.get(&conn).map_or(0, |k| k.typed_at).max(p.typed_at);
                c.conns.insert(conn, ConnInfo { provider: who.clone(), typed_at: typed });
            } else {
                c.conns.remove(&conn);
            }
        }
        if p.on {
            i.store.saw(&who.client, &who.instance, now);
        } else if !i.lock().conns.values().any(|k| k.provider == who) {
            i.store.forget_provider(&who.client, &who.instance);
        }
        i.changed();
    }

    /// A provider wrote its texts, or could not.
    pub fn texts(&self, conn: u64, reply: TextsReply) {
        let i = &self.inner;
        {
            let mut c = i.lock();
            if let Some(p) = c.pending.get_mut(&reply.reference).filter(|p| p.conn == conn && p.reply.is_none()) {
                p.reply = Some(match reply.error.clone() {
                    Some(e) => Err(e),
                    None => Ok(reply),
                });
            }
        }
        i.cv.notify_all();
    }

    /// A connection ended.
    pub fn disconnected(&self, conn: u64) {
        let i = &self.inner;
        let now = i.now();
        let gone = {
            let mut c = i.lock();
            for p in c.pending.values_mut().filter(|p| p.conn == conn && p.reply.is_none()) {
                p.reply = Some(Err("it went away".into()));
            }
            c.conns.remove(&conn)
        };
        if let Some(g) = gone {
            // It was connected until now.
            i.store.saw(&g.provider.client, &g.provider.instance, now);
        }
        i.cv.notify_all();
    }

    /// The settings changed: learning turned off stops a run, and the texts and resume state it left go, and a pause with them.
    pub fn settings_changed(&self, old: &Settings, new: &Settings) {
        let i = &self.inner;
        if !new.personalise && old.personalise {
            i.stop_and_clean();
            i.store.set_paused(None);
        }
        i.changed();
    }

    /// The host ends: the run is told to save its place (it ends by itself), and the schedule stops being watched.
    pub fn stop(&self) {
        let i = &self.inner;
        i.lock().ending = true;
        i.halt(Halt::Shutdown);
        i.cv.notify_all();
    }

    /// The known clients, for a test or the settings page: those seen in the last 14 days.
    pub fn known_providers(&self) -> Vec<Provider> {
        let now = self.inner.now();
        let window = self.inner.cfg.timings.known_for.as_millis() as u64;
        self.inner
            .store
            .get()
            .providers
            .iter()
            .filter(|s| now.saturating_sub(s.at) <= window)
            .map(|s| Provider::new(&s.client, &s.instance))
            .collect()
    }
}

/// What a crashed run left of the person's words goes: the texts (the resume state and `job.json` stay).
pub(crate) fn remove_leftover_texts(l: &Layout) {
    let _ = std::fs::remove_file(l.texts());
    if let Ok(rd) = std::fs::read_dir(l.work()) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("texts-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

impl Inner {
    /// Looks at the schedule every ten minutes (the first time after a minute).
    fn check_loop(self: Arc<Self>) {
        let mut wait = self.cfg.timings.check_first;
        loop {
            {
                let mut c = self.lock();
                let end = Instant::now() + wait;
                while !c.ending {
                    let left = end.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    c = self.cv.wait_timeout(c, left).unwrap_or_else(|e| e.into_inner()).0;
                }
                if c.ending {
                    return;
                }
            }
            self.check(self.now());
            wait = self.cfg.timings.check_every;
        }
    }
}
