//! A world for the tests of learning: a fake `python` (a shell script that behaves as flag files in a folder say), fake providers of
//! texts, hooks that note what they were asked, fake Pythons, a clock a test holds, and a fake nvidia-smi.
#![allow(dead_code)]
#![cfg(unix)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use grayling_learn::gpu::{Arch, GpuEnv, Platform};
use grayling_learn::{Cancel, Clock, Config, Hooks, Layout, Learner, Provider, Pythons, Release, Settings, Timings};
use grayling_protocol::messages::*;

pub type SmiSlot = Arc<Mutex<Option<SmiFn>>>;

pub const T0: u64 = 1_800_000_000_000;

// ---- the clock -------------------------------------------------------------------------------------------------------------

pub struct FakeClock(pub AtomicU64);

impl FakeClock {
    pub fn new(at: u64) -> Arc<FakeClock> {
        Arc::new(FakeClock(AtomicU64::new(at)))
    }
    pub fn set(&self, at: u64) {
        self.0.store(at, Ordering::SeqCst);
    }
    pub fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
    pub fn at(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> u64 {
        self.at()
    }
}

// ---- the providers -----------------------------------------------------------------------------------------------------------

#[derive(Clone)]
pub struct Line {
    pub kind: &'static str,
    pub ts: u64,
    pub text: String,
}

pub fn user(ts: u64, text: &str) -> Line {
    Line { kind: "user", ts, text: text.into() }
}

#[derive(Clone)]
pub enum Behavior {
    /// Writes the lines that are in the bounds, and says how many.
    Write(Arc<Mutex<Vec<Line>>>),
    /// Says it could not.
    Error(String),
    /// The connection is gone when it is asked (the host could not send).
    Vanish,
    /// Is asked and never answers.
    Silent,
    /// Is asked, then the connection ends.
    Disappear,
}

pub fn lines(l: Vec<Line>) -> Behavior {
    Behavior::Write(Arc::new(Mutex::new(l)))
}

// ---- the hooks -----------------------------------------------------------------------------------------------------------------

pub struct FakeHooks {
    pub settings: Mutex<Settings>,
    pub used_at: Mutex<Option<u64>>,
    pub release: Mutex<Result<Release, String>>,
    /// Megabytes free; None: cannot be told.
    pub memory_mb: Mutex<Option<u64>>,
    pub last_request: AtomicU64,
    pub providers: Mutex<BTreeMap<u64, Behavior>>,
    pub learner: Mutex<Option<Learner>>,
    pub log: Mutex<Vec<String>>,
    pub events: Mutex<Vec<TextsEvent>>,
    pub tracked: Mutex<Vec<(u32, String)>>,
    pub leftover: AtomicBool,
    /// Called as the models are told to let go (a test looks at the folders then).
    pub on_unload: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl FakeHooks {
    pub fn note(&self, s: impl Into<String>) {
        self.log.lock().unwrap().push(s.into());
    }
    pub fn count(&self, s: &str) -> usize {
        self.log.lock().unwrap().iter().filter(|l| *l == s).count()
    }
    fn learner(&self) -> Learner {
        self.learner.lock().unwrap().clone().expect("a learner")
    }
}

impl Hooks for FakeHooks {
    fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }
    fn used_at(&self) -> Option<u64> {
        *self.used_at.lock().unwrap()
    }
    fn release(&self) -> Result<Release, String> {
        self.release.lock().unwrap().clone()
    }
    fn memory_available(&self) -> Option<u64> {
        self.memory_mb.lock().unwrap().map(|m| m * 1024 * 1024)
    }
    fn last_request_at(&self) -> u64 {
        self.last_request.load(Ordering::SeqCst)
    }
    fn send_texts(&self, conn: u64, event: TextsEvent) -> bool {
        self.events.lock().unwrap().push(event.clone());
        let b = self.providers.lock().unwrap().get(&conn).cloned();
        let learner = self.learner();
        match b {
            None | Some(Behavior::Vanish) => false,
            Some(Behavior::Silent) => true,
            Some(Behavior::Disappear) => {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(60));
                    learner.disconnected(conn);
                });
                true
            }
            Some(Behavior::Error(e)) => {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(10));
                    learner.texts(conn, TextsReply { reference: event.reference, user: 0, agent: 0, doc: 0, fresh: 0, error: Some(e) });
                });
                true
            }
            Some(Behavior::Write(all)) => {
                let mut out = String::new();
                let (mut u, mut a, mut d, mut fresh) = (0, 0, 0, 0);
                for l in all.lock().unwrap().iter().filter(|l| l.ts > event.since && l.ts <= event.until) {
                    match l.kind {
                        "user" => u += 1,
                        "agent" => a += 1,
                        _ => d += 1,
                    }
                    if l.kind != "agent" && l.ts > event.fresh_since {
                        fresh += 1;
                    }
                    out.push_str(&serde_json::json!({"kind": l.kind, "text": l.text, "ts": l.ts}).to_string());
                    out.push('\n');
                }
                fs::write(&event.file, out).unwrap();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(5));
                    learner.texts(conn, TextsReply { reference: event.reference, user: u, agent: a, doc: d, fresh, error: None });
                });
                true
            }
        }
    }
    fn changed(&self) {}
    fn unload_models(&self) {
        self.note("unload");
        if let Some(f) = &*self.on_unload.lock().unwrap() {
            f();
        }
    }
    fn personal_changed(&self) {
        self.note("personal");
    }
    fn track_train(&self, pid: u32, marker: &str) {
        self.tracked.lock().unwrap().push((pid, marker.to_string()));
        self.note("track");
    }
    fn untrack_train(&self, _pid: u32) {
        self.note("untrack");
    }
    fn leftover_training(&self) -> bool {
        self.leftover.load(Ordering::SeqCst)
    }
}

// ---- the Pythons ---------------------------------------------------------------------------------------------------------------

pub struct FakePythons {
    pub cpu: PathBuf,
    pub gpu: PathBuf,
    pub cpu_ready: AtomicBool,
    pub gpu_ready: AtomicBool,
    /// While set, setting up waits (and gives up when cancelled).
    pub gate: AtomicBool,
    pub gpu_fails: AtomicBool,
    pub cpu_fails: AtomicBool,
    pub calls: Mutex<Vec<String>>,
}

impl FakePythons {
    pub fn count(&self, s: &str) -> usize {
        self.calls.lock().unwrap().iter().filter(|l| l.as_str() == s).count()
    }
    fn wait(&self, cancel: &Cancel) -> Result<(), String> {
        while self.gate.load(Ordering::SeqCst) {
            if cancel.is_cancelled() {
                return Err("Stopped".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
}

impl Pythons for FakePythons {
    fn cpu_ready(&self) -> bool {
        self.cpu_ready.load(Ordering::SeqCst)
    }
    fn prepare_cpu(&self, report: &dyn Fn(String), cancel: &Cancel) -> Result<(), String> {
        self.calls.lock().unwrap().push("prepare_cpu".into());
        report("Installing PyTorch".into());
        self.wait(cancel)?;
        if self.cpu_fails.load(Ordering::SeqCst) {
            return Err("no network".into());
        }
        self.cpu_ready.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn gpu_ready(&self, _tag: &str) -> bool {
        self.gpu_ready.load(Ordering::SeqCst)
    }
    fn prepare_gpu(&self, tag: &str, report: &dyn Fn(String), cancel: &Cancel) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("prepare_gpu:{tag}"));
        report("Installing PyTorch for the graphics card".into());
        self.wait(cancel)?;
        if self.gpu_fails.load(Ordering::SeqCst) {
            return Err("no network".into());
        }
        self.gpu_ready.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn cpu_python(&self) -> PathBuf {
        self.cpu.clone()
    }
    fn gpu_python(&self) -> PathBuf {
        self.gpu.clone()
    }
}

// ---- the fake trainer ----------------------------------------------------------------------------------------------------------

/// The trainer: `<python> -I train.py --texts … --out …`. Every start is a line in `<ctl>/log` (tab separated `key=value`); flag
/// files in `<ctl>` decide what it does: `hold` (waits, with a first progress line), `fail` (exit 1), `code2`, `nothing` (exit 3),
/// `gpufail` (exit 1 on the card), `slowterm` (a second to save after SIGTERM), `ignoreterm` (never leaves by SIGTERM).
const SCRIPT: &str = r#"#!/bin/sh
CTL="__CTL__"
texts=; out=; device=; threads=; seed=; resume=0
all="$*"
shift 2
while [ $# -gt 0 ]; do
  case "$1" in
    --texts) texts=$2; shift;;
    --out) out=$2; shift;;
    --device) device=$2; shift;;
    --threads) threads=$2; shift;;
    --seed) seed=$2; shift;;
    --resume) resume=1;;
  esac
  shift
done
mode=$(stat -c %a "$texts" 2>/dev/null || stat -f %Lp "$texts" 2>/dev/null)
sha=$(sha256sum "$texts" 2>/dev/null | cut -d' ' -f1)
n=$(wc -l < "$texts" 2>/dev/null | tr -d ' ')
ni=$(ps -o ni= -p $$ | tr -d ' ')
had=0; [ -f "$out/state.pt" ] && had=1
printf 'pid=%s\tpy=%s\tnice=%s\tmode=%s\tsha=%s\ttexts=%s\tdevice=%s\tcvd=%s\torder=%s\tomp=%s\thad=%s\tcwd=%s\targs=%s\n' "$$" "$(basename "$0")" "$ni" "$mode" "$sha" "$n" "$device" "$CUDA_VISIBLE_DEVICES" "$CUDA_DEVICE_ORDER" "$OMP_NUM_THREADS" "$had" "$(pwd)" "$all" >> "$CTL/log"
on_term() {
  [ -f "$CTL/slowterm" ] && sleep 1
  mkdir -p "$out"; echo resume > "$out/state.pt"
  echo termsaved >> "$CTL/events"
  exit 143
}
[ -f "$CTL/ignoreterm" ] && trap '' TERM || trap on_term TERM
[ -f "$CTL/fail" ] && { echo "Traceback: boom" >&2; echo "ValueError: it broke" >&2; exit 1; }
[ -f "$CTL/code2" ] && { echo "usage: train.py" >&2; exit 2; }
[ -f "$CTL/nothing" ] && exit 3
[ -f "$CTL/gpufail" ] && [ "$device" = cuda ] && { echo "CUDA out of memory" >&2; exit 1; }
echo '{"progress": {"done": 0, "total": 2}}'
if [ -f "$CTL/hold" ]; then
  echo '{"progress": {"done": 1, "total": 2}, "loss": 1.0}'
  while [ -f "$CTL/hold" ]; do sleep 0.05; done
fi
echo '{"progress": {"done": 2, "total": 2}, "loss": 0.5}'
mkdir -p "$out/.resume"
echo weights > "$out/model.safetensors"; echo '{}' > "$out/config.json"; echo '{}' > "$out/meta.json"
echo x > "$out/resume.pt"; echo x > "$out/state.pt"; echo x > "$out/a.part"
echo '{"done": true, "tokens": 1234, "seconds": 1.5, "languages": {"eng_Latn": 1000}}'
"#;

/// One start of the trainer, as it logged itself.
#[derive(Debug, Clone)]
pub struct Run {
    pub kv: BTreeMap<String, String>,
}

impl Run {
    pub fn get(&self, k: &str) -> &str {
        self.kv.get(k).map(String::as_str).unwrap_or("")
    }
    pub fn argv(&self) -> Vec<String> {
        self.get("args").split(' ').map(str::to_string).collect()
    }
    /// The value after an option.
    pub fn arg(&self, name: &str) -> String {
        let a = self.argv();
        a.iter().position(|x| x == name).and_then(|i| a.get(i + 1)).cloned().unwrap_or_default()
    }
    pub fn has(&self, name: &str) -> bool {
        self.argv().iter().any(|x| x == name)
    }
}

// ---- the world -----------------------------------------------------------------------------------------------------------------

pub struct World {
    pub dir: tempfile::TempDir,
    pub data: PathBuf,
    pub ctl: PathBuf,
    pub release: PathBuf,
    pub layout: Layout,
    pub clock: Arc<FakeClock>,
    pub hooks: Arc<FakeHooks>,
    pub pythons: Arc<FakePythons>,
    pub smi: SmiSlot,
    pub learner: Learner,
    pub timings: Timings,
    pub platform: Platform,
    pub arch: Arch,
    pub gpu_env: GpuEnv,
}

pub fn fake_hooks(release: &Path, used_at: u64) -> Arc<FakeHooks> {
    Arc::new(FakeHooks {
        settings: Mutex::new(Settings { train_threads: 3, user_weight: 6, train_gpu: false, ..Settings::default() }),
        used_at: Mutex::new(Some(used_at)),
        release: Mutex::new(Ok(Release { dir: release.to_path_buf(), base: "base-1".into() })),
        memory_mb: Mutex::new(Some(12_000)),
        last_request: AtomicU64::new(0),
        providers: Mutex::new(BTreeMap::new()),
        learner: Mutex::new(None),
        log: Mutex::new(Vec::new()),
        events: Mutex::new(Vec::new()),
        tracked: Mutex::new(Vec::new()),
        leftover: AtomicBool::new(false),
        on_unload: Mutex::new(None),
    })
}

pub fn fast() -> Timings {
    Timings {
        quiet: Duration::from_secs(10 * 60),
        check_first: Duration::from_secs(3600),
        check_every: Duration::from_secs(3600),
        texts_wait: Duration::from_secs(5),
        grace_stop: Duration::from_millis(300),
        grace_pause: Duration::from_secs(5),
        leftover_poll: Duration::from_millis(20),
        gpu_look_gap: Duration::ZERO,
        poll: Duration::from_millis(5),
        ..Timings::default()
    }
}

impl World {
    pub fn new() -> World {
        World::with(|_| {})
    }

    pub fn with(f: impl FnOnce(&mut Timings)) -> World {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let ctl = dir.path().join("ctl");
        let release = dir.path().join("release");
        for d in [&data, &ctl, &release.join("replay")] {
            fs::create_dir_all(d).unwrap();
        }
        let script = |name: &str| {
            let p = dir.path().join(name);
            fs::write(&p, SCRIPT.replace("__CTL__", &ctl.to_string_lossy())).unwrap();
            make_executable(&p);
            p
        };
        let pythons = Arc::new(FakePythons {
            cpu: script("fake-python"),
            gpu: script("fake-gpu-python"),
            cpu_ready: AtomicBool::new(true),
            gpu_ready: AtomicBool::new(false),
            gate: AtomicBool::new(false),
            gpu_fails: AtomicBool::new(false),
            cpu_fails: AtomicBool::new(false),
            calls: Mutex::new(Vec::new()),
        });
        let hooks = fake_hooks(&release, T0 - 1000);
        let mut timings = fast();
        f(&mut timings);
        let clock = FakeClock::new(T0);
        let smi = Arc::new(Mutex::new(None));
        let gpu_env = GpuEnv { cuda_visible_devices: Some(String::new()), gpus: None, nvidia_smi: None };
        let layout = Layout::new(&data);
        let learner = new_learner(&layout, &timings, Platform::Linux, Arch::X64, &gpu_env, &smi, &clock, &hooks, &pythons);
        World {
            layout,
            dir,
            data,
            ctl,
            release,
            clock,
            hooks,
            pythons,
            smi,
            learner,
            timings,
            platform: Platform::Linux,
            arch: Arch::X64,
            gpu_env,
        }
    }

    /// A host that starts again on the same folders (what was kept stays; the old learner is left to end its thread).
    pub fn restart(&mut self) {
        self.learner = new_learner(
            &self.layout,
            &self.timings,
            self.platform,
            self.arch,
            &self.gpu_env,
            &self.smi,
            &self.clock,
            &self.hooks,
            &self.pythons,
        );
    }

    /// A provider is connected with some lines.
    pub fn provider(&self, conn: u64, client: &str, behavior: Behavior) {
        self.hooks.providers.lock().unwrap().insert(conn, behavior);
        self.learner.provide(conn, Provider::new(client, ""), Provide { on: true, typed_at: 0 });
    }

    pub fn flag(&self, name: &str, on: bool) {
        let p = self.ctl.join(name);
        if on {
            fs::write(&p, "").unwrap();
        } else {
            let _ = fs::remove_file(&p);
        }
    }

    pub fn runs(&self) -> Vec<Run> {
        fs::read_to_string(self.ctl.join("log"))
            .unwrap_or_default()
            .lines()
            .map(|l| Run { kv: l.split('\t').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect() })
            .collect()
    }

    pub fn events_log(&self) -> String {
        fs::read_to_string(self.ctl.join("events")).unwrap_or_default()
    }

    pub fn settings(&self, f: impl FnOnce(&mut Settings)) {
        let old = self.hooks.settings();
        let mut s = old.clone();
        f(&mut s);
        *self.hooks.settings.lock().unwrap() = s.clone();
        self.learner.settings_changed(&old, &s);
    }

    pub fn status(&self) -> TrainingStatus {
        self.learner.training()
    }

    pub fn state(&self) -> TrainState {
        self.status().state
    }

    pub fn has_model(&self) -> bool {
        self.layout.personal().join("model.safetensors").exists()
    }

    /// What learning keeps in learn.json (a card held back that is past its day does not count).
    pub fn learner_state(&self) -> grayling_learn::state::Data {
        let mut d = grayling_learn::state::StateFile::open(&self.layout.state_file()).get();
        d.gpu_hold = d.gpu_hold.filter(|h| h.until > self.clock.at());
        d
    }

    pub fn work(&self) -> PathBuf {
        self.layout.work()
    }

    /// `now`, then waits for the run to end.
    pub fn learn_to_end(&self) {
        self.learner.learn(LearnAction::Now).unwrap();
        self.end();
    }

    pub fn end(&self) {
        assert!(self.learner.settled(Duration::from_secs(20)), "the run did not end");
    }

    pub fn wait_runs(&self, n: usize) -> Vec<Run> {
        until(&format!("{n} trainer start(s)"), || (self.runs().len() >= n).then(|| self.runs()))
    }

    /// Waits for a run with `hold` to be at its first progress.
    pub fn wait_progress(&self) {
        until("its first progress", || self.status().progress.filter(|p| p.done == 1));
    }
}

#[allow(clippy::too_many_arguments)]
fn new_learner(
    layout: &Layout,
    timings: &Timings,
    platform: Platform,
    arch: Arch,
    gpu_env: &GpuEnv,
    smi: &SmiSlot,
    clock: &Arc<FakeClock>,
    hooks: &Arc<FakeHooks>,
    pythons: &Arc<FakePythons>,
) -> Learner {
    let smi = smi.clone();
    let cfg = Config {
        layout: layout.clone(),
        timings: timings.clone(),
        cpus: 8,
        platform,
        arch,
        gpu_env: gpu_env.clone(),
        smi: Some(Arc::new(move |args: &[&str]| {
            let f = smi.lock().unwrap().clone();
            f.and_then(|f| f(args))
        })),
        clock: clock.clone(),
        max_own_tokens: grayling_learn::MAX_OWN_TOKENS,
    };
    let l = Learner::new(cfg, hooks.clone(), pythons.clone());
    *hooks.learner.lock().unwrap() = Some(l.clone());
    l.start();
    l
}

pub fn make_executable(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Waits for something (polling), at most 20 s.
pub fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn mode(p: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p).unwrap().permissions().mode() & 0o777
}

/// The niceness a trainer started with `nice -n 19` has: 19 more than this test process has, at most the system's largest (19 on
/// Linux, 20 on macOS). GitHub's macOS runners run their processes at -10, so there it is 9; elsewhere it is 19.
pub fn expected_nice() -> String {
    let own: i64 = std::process::Command::new("ps")
        .args(["-o", "ni=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(0);
    let largest = if cfg!(target_os = "macos") { 20 } else { 19 };
    (own + 19).min(largest).to_string()
}

/// A fake nvidia-smi answer: the cards (csv), the driver's CUDA version, the apps on cards.
pub type SmiFn = Arc<dyn Fn(&[&str]) -> Option<String> + Send + Sync>;

pub fn smi_with(rows: &'static str, cuda: &'static str) -> SmiFn {
    Arc::new(move |args: &[&str]| {
        if args.is_empty() {
            return Some(format!("| NVIDIA-SMI 550.54  Driver Version: 550.54  CUDA Version: {cuda} |"));
        }
        match args[0] {
            "--query-gpu=index,uuid" | "--query-compute-apps=gpu_uuid,used_memory" => Some(String::new()),
            _ => Some(rows.to_string()),
        }
    })
}
