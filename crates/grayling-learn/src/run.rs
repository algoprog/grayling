//! One run of learning: the texts from the providers, train.py at the lowest priority, the new model in the place of the old.
//! A port of the `Trainer` of Hydor's server/suggest/train.ts.
//!
//! Every run starts from the published model and learns from all of the person's writing (its newest part), so the personal model
//! never drifts from a copy of a copy. It has something to learn only when more was written after the last run's cut-off. train.py
//! saves a resume state as it goes and writes the new model only at its end.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use grayling_protocol::messages::*;

use crate::gpu::{ChooseOptions, GPU_ROOMY_MB, Kind, Pick, choose_device};
use crate::learner::{Halt, Inner, Pending, Provider, plural};
use crate::personal::{PersonalState, has_personal, personal_state, swap_in};
use crate::scripts;
use crate::state::LastDevice;
use crate::traits::{Release, train_threads};
use crate::util::{create_private, keep_private, mk_private, which, write_private};

/// How much of the person's own text a run learns from, newest first (`--max-tokens`): every run reads all their writing, so this
/// keeps a run on the processor to a bounded time however much has been written. About 4 million tokens is some 3 million words,
/// years of typing; only a person who has written more leaves out their oldest.
pub const MAX_OWN_TOKENS: u64 = 4_000_000;
/// Public text replayed per token of the person's own (`--replay-ratio`): half a token, so one of public text to two of theirs.
pub const REPLAY_RATIO: f64 = 0.5;
const BATCH_TOKENS: u64 = 4096;

/// The seed of a run (`--seed`): from the time its texts were read up to, so each run draws other passages of the replayed public
/// text, and a run that is resumed keeps its seed (its bounds are kept in job.json).
pub fn run_seed(until: u64) -> u64 {
    until / 1000 % 2_147_483_647
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Outcome {
    pub ok: bool,
    pub why: String,
    /// Nothing to learn from: not a failure.
    pub nothing: bool,
    pub halted: Option<Halt>,
    pub tokens: Option<u64>,
    /// It counts as an attempt (the schedule's gap starts again from it).
    pub attempt: bool,
}

struct Counts {
    user: u64,
    agent: u64,
    doc: u64,
    fresh: u64,
    providers: Vec<Provider>,
}

enum Collect {
    Halted,
    Unavailable,
    Failed(String),
}

#[derive(Debug, Default)]
struct Finished {
    tokens: Option<u64>,
    languages: Option<BTreeMap<String, u64>>,
    dev_nll: Option<f64>,
    seconds: Option<f64>,
}

enum Trained {
    Ok(Finished),
    Fail { why: String, nothing: bool },
}

fn running(started_at: u64, detail: String, progress: Option<TrainProgress>, device: Option<Device>) -> TrainingStatus {
    TrainingStatus {
        state: TrainState::Running,
        started_at: Some(started_at),
        progress,
        detail: Some(detail),
        device,
        ..TrainingStatus::idle()
    }
}

impl Inner {
    /// The run's thread: leftover runs of an earlier host are waited for, then the run, then what follows it.
    pub(crate) fn run_loop(self: Arc<Self>) {
        loop {
            let started_at = self.now();
            while self.hooks.leftover_training() && !self.stopping() {
                std::thread::sleep(self.cfg.timings.leftover_poll);
            }
            let s = self.hooks.settings();
            // Turned off while it waited, or paused meanwhile: nothing is started.
            let out = if self.stopping() || !s.personalise || self.store.paused().is_some() { None } else { Some(self.go(started_at)) };
            if let Some(out) = &out {
                self.finish(out);
            } else {
                self.set_status(|t| *t = TrainingStatus::idle());
            }
            let mut c = self.lock();
            if c.restart && !c.ending {
                c.restart = false;
                c.halted = None;
                c.kill_at = None;
                c.cancel = crate::traits::Cancel::new();
                c.status = running(self.now(), "Reading what you wrote".into(), None, None);
                drop(c);
                self.changed();
                continue;
            }
            c.running = false;
            c.pid = None;
            if c.clean_after {
                let _ = fs::remove_dir_all(self.cfg.layout.work());
                c.clean_after = false;
            }
            drop(c);
            self.cv.notify_all();
            self.changed();
            return;
        }
    }

    /// What the host does around a run that ended.
    fn finish(&self, out: &Outcome) {
        // A run that was stopped or paused is not an attempt (the schedule is not moved by it; a stop moves it itself).
        if out.attempt && (out.ok || out.halted.is_none()) {
            self.store.set_attempt(self.now());
        }
        // A run that finished as the pause came is finished: nothing is left to resume.
        if out.ok {
            self.store.set_paused(None);
            self.hooks.personal_changed();
        }
        self.changed();
    }

    fn fail(&self, why: &str, nothing: bool) -> Outcome {
        let halted = self.halted();
        // Ended on purpose: nothing to explain (a pause is shown as one, and a stop is the person's own).
        self.set_status(|t| {
            *t = TrainingStatus {
                state: if nothing { TrainState::Idle } else { TrainState::Failed },
                detail: if halted.is_some() { None } else { Some(why.to_string()) },
                ..TrainingStatus::idle()
            }
        });
        Outcome { ok: false, why: why.to_string(), nothing, halted, tokens: None, attempt: true }
    }

    fn ended(&self) -> &'static str {
        if self.dropped() { "Stopped" } else { "Paused" }
    }

    fn go(self: &Arc<Self>, started_at: u64) -> Outcome {
        let out = match self.go_inner(started_at) {
            Ok(o) => o,
            Err(e) => {
                let nothing = self.stopping();
                let why = if nothing {
                    self.ended().to_string()
                } else if e.is_empty() {
                    "Personalising failed".into()
                } else {
                    e
                };
                self.fail(&why, nothing)
            }
        };
        // The texts are the person's own words: they do not stay beyond the run (a resume reads them again, bounded the same).
        let _ = fs::remove_file(self.cfg.layout.texts());
        out
    }

    fn go_inner(self: &Arc<Self>, started_at: u64) -> Result<Outcome, String> {
        let l = &self.cfg.layout;
        let Ok(release) = self.hooks.release() else { return Ok(self.fail("The small model is not available yet", false)) };
        self.set_status(|t| *t = running(started_at, "Reading what you wrote".into(), None, None));
        let settings = self.hooks.settings();
        mk_private(&l.personal()).map_err(|e| e.to_string())?;
        mk_private(&l.work()).map_err(|e| e.to_string())?;
        // Every run is a fresh run: it starts from the published model and reads all the person's writing (up to the time it began),
        // so a model is never a copy of a copy. Fresh text is writing after the last run's cut-off (`since`) or writing from a
        // source that was left out. A stopped run reads again up to the same time. The trainer checks the input hash before
        // using a checkpoint. When the published model changes, all the writing counts as new.
        let saved = if has_personal(&l.personal()) { personal_state(&l.personal()) } else { None };
        let saved = saved.filter(|s| s.base.as_deref() == Some(release.base.as_str()));
        let since = saved.as_ref().map_or(0, |s| s.since);
        let (mut since, mut until, mut seed, mut resumed) = (since, started_at, run_seed(started_at), false);
        if let Some(j) = fs::read(l.job()).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) {
            // A run begun from another published model (or from none we know of) is not gone on with: it starts over from this one.
            if let (Some(s), Some(u), true, true) =
                (j["since"].as_u64(), j["until"].as_u64(), j["base"].as_str() == Some(release.base.as_str()), l.out().exists())
            {
                (since, until, resumed) = (s, u, true);
                // A run begun by a version that drew every run's replay with seed 0 goes on with it (its resume state is made with it).
                seed = j["seed"].as_u64().unwrap_or(0);
            }
        }
        if !resumed {
            let _ = fs::remove_dir_all(l.out());
        }
        let n = match self.collect(until, since, saved.as_ref().and_then(|s| s.providers.as_deref())) {
            Ok(n) => n,
            Err(Collect::Halted) => return Ok(self.fail(self.ended(), true)),
            Err(Collect::Unavailable) => {
                let mut o = self.fail("Nothing new to learn from", true);
                o.attempt = false;
                return Ok(o);
            }
            Err(Collect::Failed(why)) => {
                // Not an attempt: the next check tries again.
                let mut o = self.fail(&why, false);
                o.attempt = false;
                return Ok(o);
            }
        };
        if self.stopping() {
            return Ok(self.fail(self.ended(), true));
        }
        let count = n.user + n.agent + n.doc;
        if count == 0 || n.fresh == 0 {
            let _ = fs::remove_file(l.job());
            return Ok(self.fail("Nothing new to learn from", true));
        }
        let job = serde_json::json!({ "since": since, "until": until, "seed": seed, "base": release.base,
            "texts": { "user": n.user, "agent": n.agent, "doc": n.doc, "fresh": n.fresh } });
        write_private(&l.job(), job.to_string().as_bytes()).map_err(|e| e.to_string())?;
        let threads = train_threads(&settings, self.cfg.cpus);
        let learning = format!("Learning from {count} text{}", plural(count));
        self.set_status(|t| *t = running(started_at, learning.clone(), Some(TrainProgress { done: 0, total: 0 }), None));
        // Where to learn: the graphics card when there is one to use, else the processor (and why not, for the page).
        let mut pick = self.choose(settings.train_gpu);
        if self.stopping() {
            return Ok(self.fail(self.ended(), true));
        }
        self.remember(&pick);
        let mut python = self.pythons.cpu_python();
        if pick.kind == Kind::Cuda {
            let tag = pick.tag.clone().unwrap_or_default();
            let prepared = self.prepare_gpu(&tag, started_at);
            if self.stopping() {
                return Ok(self.fail(self.ended(), true));
            }
            match prepared {
                Ok(()) => python = self.pythons.gpu_python(),
                Err(why) => {
                    pick = Pick::cpu_because(why);
                    self.remember(&pick);
                }
            }
        }
        // The processor (and a Mac's graphics chip) learns from the first environment: PyTorch goes into it the first time.
        if pick.kind != Kind::Cuda {
            let t = self.prepare_torch(started_at, &pick);
            if self.stopping() {
                return Ok(self.fail(self.ended(), true));
            }
            if let Err(why) = t {
                return Ok(self.fail(&why, false));
            }
        }
        let script = scripts::ensure(&l.scripts_root()).map_err(|e| format!("The trainer's scripts could not be written: {e}"))?;
        let attempt = |p: &Pick, py: &Path| {
            self.set_status(|t| *t = running(started_at, learning.clone(), Some(TrainProgress { done: 0, total: 0 }), Some(p.device())));
            let args = self.args(&script, &release, &settings, threads, p, seed);
            self.spawn_train(py, &args, &script, self.env_for(threads, p))
        };
        let mut done = attempt(&pick, &python);
        if matches!(done, Trained::Fail { nothing: false, .. }) && !self.stopping() && pick.kind != Kind::Cpu {
            // The graphics card did not work (out of memory, a driver that fails): this run goes on at once on the processor from its
            // resume state, and the card is left alone for a day.
            let why = format!("Learning on the graphics card failed: {}", fail_why(&done));
            self.store.hold_gpu(&why, self.now());
            pick = Pick::cpu_because(why);
            self.remember(&pick);
            let t = self.prepare_torch(started_at, &pick);
            if self.stopping() {
                return Ok(self.fail(self.ended(), true));
            }
            if let Err(why) = t {
                return Ok(self.fail(&why, false));
            }
            done = attempt(&Pick::cpu(), &self.pythons.cpu_python());
            // A processor that fails the same way says it was not the card.
            if matches!(done, Trained::Fail { nothing: false, .. }) && !self.stopping() {
                self.store.release_gpu();
            }
        }
        let finished = match done {
            Trained::Ok(f) => f,
            Trained::Fail { why, nothing: true } => {
                // train.py found nothing it can learn from in these texts (all too short, say): not a failure, and not to be tried again.
                let _ = fs::remove_file(l.job());
                let _ = fs::remove_dir_all(l.out());
                return Ok(self.fail(&why, true));
            }
            Trained::Fail { why, .. } => {
                let nothing = self.stopping();
                return Ok(self.fail(&why, nothing));
            }
        };
        // Stopped or forgotten as it ended: its model is not put in (a pause that came as it ended is too late: the run is done).
        if self.dropped() {
            return Ok(self.fail(self.ended(), true));
        }
        // The new model is complete in out: it takes the place of the old one, which stays until it has.
        if let Ok(rd) = fs::read_dir(l.out()) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if name.starts_with("resume") || [".pt", ".part", ".tmp"].iter().any(|x| name.ends_with(x)) {
                    let p = e.path();
                    let _ = if p.is_dir() { fs::remove_dir_all(&p) } else { fs::remove_file(&p) };
                }
            }
        }
        let state = PersonalState {
            trained_at: self.now(),
            since: until,
            providers: Some(n.providers),
            base: Some(release.base.clone()),
            tokens: finished.tokens,
            languages: finished.languages.clone(),
            dev_nll: finished.dev_nll,
            seconds: finished.seconds,
        };
        write_private(&l.out().join("state.json"), &serde_json::to_vec(&state).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        // Whoever holds the old model's files lets go first (Windows will not move them otherwise).
        self.hooks.unload_models();
        if self.dropped() {
            return Ok(self.fail(self.ended(), true));
        }
        let next = l.next();
        let _ = fs::remove_dir_all(&next);
        fs::rename(l.out(), &next).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(l.texts());
        swap_in(l).map_err(|e| e.to_string())?;
        keep_private(&l.personal());
        self.set_status(|t| *t = TrainingStatus::idle());
        Ok(Outcome { ok: true, why: String::new(), nothing: false, halted: self.halted(), tokens: finished.tokens, attempt: true })
    }

    // ---- the texts ---------------------------------------------------------------------------------------------------------

    /// Asks connected providers to write into private files and joins the successful exports into `texts.jsonl`.
    fn collect(&self, until: u64, fresh_since: u64, previous: Option<&[Provider]>) -> Result<Counts, Collect> {
        let l = &self.cfg.layout;
        let mut chosen: BTreeMap<Provider, (u64, u64)> = BTreeMap::new();
        let seq = {
            let mut c = self.lock();
            for (id, k) in &c.conns {
                if chosen.get(&k.provider).is_none_or(|(t, i)| (k.typed_at, *id) > (*t, *i)) {
                    chosen.insert(k.provider.clone(), (k.typed_at, *id));
                }
            }
            if chosen.is_empty() {
                return Err(Collect::Unavailable);
            }
            c.seq += 1;
            c.seq
        };
        let mut parts = Vec::new();
        let result = (|| -> Result<Counts, Collect> {
            let mut sends = Vec::new();
            for (i, (p, (_, conn))) in chosen.iter().enumerate() {
                let reference = format!("{seq}-{i}");
                let part = l.work().join(format!("texts-{seq}-{i}.part"));
                create_private(&part).map_err(|e| Collect::Failed(format!("The texts file could not be created: {e}")))?;
                parts.push((p.clone(), reference.clone(), part.clone()));
                self.lock().pending.insert(reference.clone(), Pending { conn: *conn, name: p.name(), reply: None });
                let fresh_since = if previous.is_some_and(|ps| !ps.contains(p)) { 0 } else { fresh_since };
                let event =
                    TextsEvent { reference: reference.clone(), file: part.to_string_lossy().into_owned(), since: 0, until, fresh_since };
                sends.push((*conn, reference, event));
            }
            for (conn, reference, event) in sends {
                if !self.hooks.send_texts(conn, event)
                    && let Some(pending) = self.lock().pending.get_mut(&reference)
                {
                    pending.reply = Some(Err("it went away".into()));
                }
            }
            let deadline = Instant::now() + self.cfg.timings.texts_wait;
            let mut c = self.lock();
            loop {
                if c.halted.is_some() {
                    return Err(Collect::Halted);
                }
                if parts.iter().all(|(_, r, _)| c.pending.get(r).is_some_and(|p| p.reply.is_some())) {
                    break;
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                c = self.cv.wait_timeout(c, left).unwrap_or_else(|e| e.into_inner()).0;
            }
            let mut counts = Counts { user: 0, agent: 0, doc: 0, fresh: 0, providers: Vec::new() };
            let mut successful = Vec::new();
            let mut error = None;
            for (provider, reference, part) in &parts {
                if let Some(pending) = c.pending.remove(reference) {
                    match pending.reply {
                        Some(Ok(reply)) => {
                            counts.user += reply.user;
                            counts.agent += reply.agent;
                            counts.doc += reply.doc;
                            counts.fresh += reply.fresh;
                            if reply.user > 0 || reply.agent > 0 || reply.doc > 0 {
                                counts.providers.push(provider.clone());
                            }
                            successful.push(part.clone());
                        }
                        reply => {
                            let why = match reply {
                                Some(Err(e)) => e,
                                _ => "it did not answer in time".into(),
                            };
                            if error.is_none() {
                                error = Some(format!("{} could not give its texts: {why}", pending.name));
                            }
                        }
                    }
                }
            }
            drop(c);
            if successful.is_empty()
                && let Some(error) = error
            {
                return Err(Collect::Failed(error));
            }
            join_parts(&successful, &l.texts()).map_err(|e| Collect::Failed(format!("The texts could not be read: {e}")))?;
            Ok(counts)
        })();
        {
            let mut c = self.lock();
            for (_, reference, _) in &parts {
                c.pending.remove(reference);
            }
        }
        for (_, _, p) in &parts {
            let _ = fs::remove_file(p);
        }
        result
    }

    // ---- where, and with what -------------------------------------------------------------------------------------------------

    /// Chooses where this run learns: the held-back card is not asked about again.
    fn choose(&self, train_gpu: bool) -> Pick {
        if !train_gpu {
            return Pick::cpu();
        }
        if let Some(h) = self.store.gpu_hold(self.now()) {
            return Pick::cpu_because(h.why);
        }
        choose_device(&ChooseOptions {
            enabled: true,
            platform: self.cfg.platform,
            arch: self.cfg.arch,
            env: self.cfg.gpu_env.clone(),
            smi: self.cfg.smi.clone(),
            look_gap: self.cfg.timings.gpu_look_gap,
        })
    }

    fn remember(&self, p: &Pick) {
        self.store.set_last_device(LastDevice { kind: p.kind.as_str().into(), name: p.name.clone(), why: p.why.clone() });
    }

    /// PyTorch's CUDA build is there (the first time it is downloaded, with the learning line saying so); not when it cannot be,
    /// and then for a day.
    fn prepare_gpu(&self, tag: &str, started_at: u64) -> Result<(), String> {
        if self.pythons.gpu_ready(tag) {
            return Ok(());
        }
        let report = |d: String| self.set_status(|t| *t = running(started_at, d, None, Some(Device { kind: "cuda".into(), name: None })));
        report("Getting PyTorch for the graphics card (about 2.5 GB, the first time)".into());
        let cancel = self.lock().cancel.clone();
        match self.pythons.prepare_gpu(tag, &report, &cancel) {
            Ok(()) => Ok(()),
            Err(_) if self.stopping() => Err("Stopped".into()),
            Err(e) => {
                let why = format!("PyTorch for the graphics card could not be set up: {e}");
                self.store.hold_gpu(&why, self.now());
                Err(why)
            }
        }
    }

    /// PyTorch's CPU build is in the first environment (the first time it is installed, with the learning line saying so).
    fn prepare_torch(&self, started_at: u64, pick: &Pick) -> Result<(), String> {
        if self.pythons.cpu_ready() {
            return Ok(());
        }
        let device = pick.device();
        let report = |d: String| self.set_status(|t| *t = running(started_at, d, None, Some(device.clone())));
        report("Getting PyTorch for learning (about 200 MB, the first time)".into());
        let cancel = self.lock().cancel.clone();
        match self.pythons.prepare_cpu(&report, &cancel) {
            Ok(()) => Ok(()),
            Err(_) if self.stopping() => Err("Stopped".into()),
            Err(e) => Err(format!("PyTorch could not be set up: {e}")),
        }
    }

    /// train.py's command line for where it learns.
    fn args(&self, script: &Path, release: &Release, s: &crate::traits::Settings, threads: usize, pick: &Pick, seed: u64) -> Vec<String> {
        let l = &self.cfg.layout;
        let p = |x: &Path| x.to_string_lossy().into_owned();
        // -I leaves out the environment's PYTHON* variables, so -B (no bytecode written beside the scripts) and -u (lines as they come,
        // for the progress) are given here.
        let mut a: Vec<String> = vec!["-I".into(), "-B".into(), "-u".into(), p(script), "--texts".into(), p(&l.texts())];
        // From the published model (never the personal one) on all of the person's writing, its newest part, and no hold-out.
        for (k, v) in [
            ("--base", p(&release.dir)),
            ("--init", p(&release.dir)),
            ("--out", p(&l.out())),
            ("--replay", p(&release.dir.join("replay"))),
            ("--lr", "5e-4".into()),
            ("--batch-tokens", BATCH_TOKENS.to_string()),
            ("--w-user", s.user_weight.to_string()),
            ("--replay-ratio", REPLAY_RATIO.to_string()),
            ("--epochs", "1".into()),
            ("--holdout", "0".into()),
            ("--max-tokens", self.cfg.max_own_tokens.to_string()),
            // The words of the text a sentence answered that go before it: the same number the engine reads when it suggests.
            ("--ctx-words", grayling_protocol::CONTEXT_WORDS.to_string()),
            // Said outright, never `auto`: the processor unless the choice was a card.
            ("--threads", threads.to_string()),
            ("--device", pick.kind.as_str().into()),
        ] {
            a.push(k.into());
            a.push(v);
        }
        a.push("--resume".into());
        a.push("--seed".into());
        a.push(seed.to_string());
        // A card with room runs the batch in one piece (the same gradient); one with less keeps train.py's smaller pieces.
        if pick.kind == Kind::Cuda && pick.free_mb.unwrap_or(u64::MAX) >= GPU_ROOMY_MB {
            a.push("--micro-tokens".into());
            a.push(BATCH_TOKENS.to_string());
        }
        a
    }

    /// The environment of the run: what a Python child needs to find its libraries and files, none of the program's secrets; no
    /// card unless it is the chosen one (`CUDA_VISIBLE_DEVICES` names only it, numbered as nvidia-smi does).
    fn env_for(&self, threads: usize, pick: &Pick) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = Vec::new();
        for k in ["PATH", "HOME", "USER", "LANG", "LC_ALL", "TMPDIR", "SYSTEMROOT", "USERPROFILE", "LOCALAPPDATA", "XDG_CACHE_HOME"] {
            if let Ok(v) = std::env::var(k) {
                env.push((k.into(), v));
            }
        }
        let mut set = |k: &str, v: String| {
            env.retain(|(x, _)| x != k);
            env.push((k.into(), v));
        };
        set("PYTHONDONTWRITEBYTECODE", "1".into());
        set("PYTHONUNBUFFERED", "1".into());
        set("CUDA_VISIBLE_DEVICES", String::new());
        set("TOKENIZERS_PARALLELISM", "false".into());
        set("OMP_NUM_THREADS", threads.to_string());
        set("MKL_NUM_THREADS", threads.to_string());
        if pick.kind == Kind::Cuda {
            set("CUDA_VISIBLE_DEVICES", pick.index.unwrap_or(0).to_string());
            set("CUDA_DEVICE_ORDER", "PCI_BUS_ID".into());
        }
        if pick.kind == Kind::Mps {
            set("PYTORCH_ENABLE_MPS_FALLBACK", "1".into());
        }
        env
    }

    // ---- the trainer -------------------------------------------------------------------------------------------------------------

    fn spawn_train(self: &Arc<Self>, python: &Path, args: &[String], script: &Path, env: Vec<(String, String)>) -> Trained {
        if self.stopping() {
            return Trained::Fail { why: "Stopped".into(), nothing: false };
        }
        // The lowest priority: `nice` (every thread of the process inherits it), or below normal on Windows.
        let nice = if cfg!(windows) { None } else { which("nice", &[]) };
        let mut cmd = match &nice {
            Some(n) => {
                let mut c = Command::new(n);
                c.args(["-n", "19"]).arg(python);
                c
            }
            None => Command::new(python),
        };
        cmd.args(args).env_clear().envs(env).current_dir(self.cfg.layout.work());
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
            cmd.creation_flags(0x0800_0000 | 0x0000_4000);
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return Trained::Fail { why: e.to_string(), nothing: false },
        };
        let pid = child.id();
        self.lock().pid = Some(pid);
        let marker = script.to_string_lossy().into_owned();
        self.hooks.track_train(pid, &marker);
        let tail: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let finished: Arc<std::sync::Mutex<Option<Finished>>> = Arc::default();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let out = child.stdout.take().map(|o| {
            let done_tx = done_tx.clone();
            let (inner, tail, finished) = (Arc::clone(self), tail.clone(), finished.clone());
            std::thread::spawn(move || {
                for line in BufReader::new(o).lines().map_while(Result::ok) {
                    let Ok(m) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                    if let Some(done) = m["progress"]["done"].as_u64() {
                        let total =
                            m["progress"]["total"].as_u64().or_else(|| m["progress"]["total"].as_f64().map(|f| f as u64)).unwrap_or(0);
                        inner.set_status(|t| t.progress = Some(TrainProgress { done, total }));
                    } else if m["done"].as_bool().unwrap_or(false) || m["done"].as_u64().is_some_and(|d| d != 0) {
                        let languages =
                            m["languages"].as_object().map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_u64()?))).collect());
                        *finished.lock().unwrap() = Some(Finished {
                            tokens: m["tokens"].as_u64(),
                            languages,
                            dev_nll: m["dev_nll"].as_f64(),
                            seconds: m["seconds"].as_f64(),
                        });
                    } else if let Some(e) = m.get("error") {
                        push_tail(&tail, &json_text(e));
                    }
                }
                let _ = done_tx.send(());
            })
        });
        let err = child.stderr.take().map(|mut e| {
            let (tail, done_tx) = (tail.clone(), done_tx.clone());
            std::thread::spawn(move || {
                let mut s = String::new();
                // Read to the end (line by line is not needed: only the last lines are kept).
                let mut buf = [0u8; 4096];
                while let Ok(n) = e.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    s.push_str(&String::from_utf8_lossy(&buf[..n]));
                    while let Some(i) = s.find('\n') {
                        let line: String = s.drain(..=i).collect();
                        push_tail(&tail, &line);
                    }
                }
                push_tail(&tail, &s);
                let _ = done_tx.send(());
            })
        });
        let (mut termed, mut killed) = (false, false);
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Ok(s),
                Ok(None) => {}
                Err(e) => break Err(e),
            }
            let (halted, kill_at) = {
                let c = self.lock();
                (c.halted, c.kill_at)
            };
            if halted.is_some() && !termed {
                termed = true;
                terminate(&mut child);
            }
            if !killed && kill_at.is_some_and(|k| Instant::now() >= k) {
                killed = true;
                let _ = child.kill();
            }
            std::thread::sleep(self.cfg.timings.poll);
        };
        // 'Close', not 'exit': the last of its output is read (the line that says it is done). A program the trainer started that
        // outlives it can hold the pipes open: they are waited for a while (a moment when it was stopped), then left.
        drop(done_tx);
        let readers = [out.is_some(), err.is_some()].into_iter().filter(|b| *b).count();
        let end = Instant::now() + if self.stopping() { Duration::from_millis(100) } else { Duration::from_secs(5) };
        for _ in 0..readers {
            if done_rx.recv_timeout(end.saturating_duration_since(Instant::now())).is_err() {
                break;
            }
        }
        self.lock().pid = None;
        self.hooks.untrack_train(pid);
        let status = match status {
            Ok(s) => s,
            Err(e) => return Trained::Fail { why: e.to_string(), nothing: false },
        };
        let finished = finished.lock().unwrap().take();
        let stopping = self.stopping();
        match (status.code(), finished) {
            (Some(0), Some(f)) => Trained::Ok(f),
            // Exit code 3: nothing in the texts to learn from (train.py's own answer, not a failure; 2 is a wrong command line).
            (Some(3), _) if !stopping => Trained::Fail { why: "Nothing new to learn from".into(), nothing: true },
            (code, _) => {
                if stopping {
                    return Trained::Fail { why: "Stopped".into(), nothing: false };
                }
                let how = how_it_ended(&status, code);
                let t = tail.lock().unwrap();
                let last: Vec<&str> = t.iter().rev().take(2).rev().map(String::as_str).collect();
                let more = if last.is_empty() { String::new() } else { format!(": {}", last.join(" ")) };
                Trained::Fail { why: format!("Personalising stopped ({how}){more}"), nothing: false }
            }
        }
    }
}

fn push_tail(tail: &std::sync::Mutex<Vec<String>>, line: &str) {
    let l = line.trim();
    if l.is_empty() {
        return;
    }
    let mut t = tail.lock().unwrap();
    t.push(l.chars().take(300).collect());
    let extra = t.len().saturating_sub(10);
    t.drain(..extra);
}

fn json_text(v: &serde_json::Value) -> String {
    v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())
}

fn fail_why(t: &Trained) -> String {
    match t {
        Trained::Fail { why, .. } => why.clone(),
        Trained::Ok(_) => String::new(),
    }
}

#[cfg(unix)]
fn how_it_ended(status: &std::process::ExitStatus, code: Option<i32>) -> String {
    use std::os::unix::process::ExitStatusExt;
    match status.signal() {
        Some(s) => signal_name(s),
        None => format!("exit {}", code.unwrap_or(-1)),
    }
}

#[cfg(not(unix))]
fn how_it_ended(_status: &std::process::ExitStatus, code: Option<i32>) -> String {
    format!("exit {}", code.unwrap_or(-1))
}

#[cfg(unix)]
fn signal_name(s: i32) -> String {
    match s {
        1 => "SIGHUP",
        2 => "SIGINT",
        6 => "SIGABRT",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        15 => "SIGTERM",
        _ => return format!("signal {s}"),
    }
    .to_string()
}

/// Asks the trainer to save its place and leave (SIGTERM; on Windows it is ended).
fn terminate(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        #[allow(unsafe_code)]
        // SAFETY: kill(2) with the process id of a child this program started and has not yet reaped; no memory is touched.
        unsafe {
            libc::kill(child.id() as i32, libc::SIGTERM);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
    }
}

/// The parts joined into one file (private), each line ending with a line feed.
fn join_parts(parts: &[PathBuf], to: &Path) -> std::io::Result<()> {
    let mut out = create_private(to)?;
    for p in parts {
        let mut r = BufReader::new(fs::File::open(p)?);
        let mut last = b'\n';
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            last = buf[n - 1];
        }
        if last != b'\n' {
            out.write_all(b"\n")?;
        }
    }
    out.flush()?;
    Ok(())
}
