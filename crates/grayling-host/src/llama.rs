//! llama-server, running Qwen3.5-0.8B-Base for the language model's share of suggestions: started when the settings and the
//! computer's memory allow, asked by the engine over HTTP on this computer's own address (`127.0.0.1`), stopped after half an
//! hour without a request, and started again if it dies (once a minute at most). A port of Hydor's server/suggest/llm.ts.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use grayling_protocol::messages::{LlmState, LlmStatus};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::Command;
use tokio::sync::{oneshot, watch};

use crate::procs::{self, Kind, Procs};

#[derive(Debug, Clone)]
pub struct LlamaConfig {
    /// How long the server has to get healthy: 2 min.
    pub load: Duration,
    /// Stopped after this long without a request: 30 min.
    pub idle: Duration,
    /// A start is not tried again sooner than this after the last one failed: 1 min.
    pub restart_gap: Duration,
    /// How often health is asked: 300 ms.
    pub poll: Duration,
    /// SIGTERM, then SIGKILL after this: 5 s.
    pub kill_grace: Duration,
}

impl Default for LlamaConfig {
    fn default() -> Self {
        LlamaConfig {
            load: Duration::from_secs(120),
            idle: Duration::from_secs(30 * 60),
            restart_gap: Duration::from_secs(60),
            poll: Duration::from_millis(300),
            kill_grace: Duration::from_secs(5),
        }
    }
}

#[derive(Debug, Clone)]
pub struct StartOptions {
    pub binary: PathBuf,
    pub gguf: PathBuf,
    pub threads: usize,
    /// The sentence-correction adapter (a LoRA GGUF): loaded and not applied (`--lora-init-without-apply`), and a second slot for it, so that a
    /// correction never holds a suggestion up. Every request then says the adapter's scale (0 for suggestions: their answers are the base
    /// model's, exactly). None: the server as it was before the adapter.
    pub adapter: Option<PathBuf>,
}

struct Inner {
    state: LlmStatus,
    url: Option<String>,
    /// The server that runs has the adapter loaded.
    adapter: bool,
    pid: Option<u32>,
    /// Counts the stops: a start that began before one gives up at its next step.
    epoch: u64,
    last_start: Option<Instant>,
    last_used: Instant,
    err: VecDeque<String>,
    /// The start that is going: its result, for whoever asks meanwhile.
    starting: Option<watch::Receiver<Option<Option<String>>>>,
    kill: Option<oneshot::Sender<()>>,
}

pub struct Llama {
    inner: Mutex<Inner>,
    cfg: LlamaConfig,
    procs: Arc<Procs>,
    on_change: Arc<dyn Fn() + Send + Sync>,
}

/// A port nobody has, found by binding to port 0 on the loopback address and letting go.
fn free_port() -> std::io::Result<u16> {
    let l = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    Ok(l.local_addr()?.port())
}

/// The environment of llama-server: a short list, no GPU, its own folder for its libraries (on every system it looks there too),
/// and no cache of earlier prompts in memory (llama.cpp keeps up to 8 GB of them, and every box typed in is another: the last
/// prompt's own state stays, and only a switch to another box reads its text again, about 0.3 s, once).
pub fn llama_env(binary: &Path) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = Vec::new();
    for k in ["PATH", "HOME", "USER", "LANG", "LC_ALL", "TMPDIR", "SYSTEMROOT", "TEMP", "TMP"] {
        if let Ok(v) = std::env::var(k) {
            env.push((k.to_string(), v));
        }
    }
    env.push(("CUDA_VISIBLE_DEVICES".into(), String::new()));
    if cfg!(unix) {
        env.push(("LD_LIBRARY_PATH".into(), binary.parent().map(|p| p.display().to_string()).unwrap_or_default()));
    }
    env.push(("LLAMA_ARG_CACHE_RAM".into(), "0".into()));
    env
}

/// llama-server's arguments.
pub fn llama_args(o: &StartOptions, port: u16) -> Vec<String> {
    // One slot of 2048 tokens for the suggestions; with the adapter two, the second for corrections (the context is shared out by slots).
    let (slots, ctx) = if o.adapter.is_some() { ("2", "4096") } else { ("1", "2048") };
    let mut a: Vec<String> = ["-m", &o.gguf.display().to_string(), "-t", &o.threads.to_string(), "-np", slots, "-c", ctx]
        .iter()
        .map(|s| s.to_string())
        .collect();
    if let Some(l) = &o.adapter {
        a.extend(["--lora".to_string(), l.display().to_string(), "--lora-init-without-apply".to_string()]);
    }
    a.extend(["--host", "127.0.0.1", "--port", &port.to_string(), "--no-webui"].iter().map(|s| s.to_string()));
    a
}

/// `GET /health` on the loopback address: whether the server says `{"status": "ok"}`. (A hand-made HTTP/1.1 request: nothing here
/// needs more, and nothing is sent anywhere else.)
async fn healthy(port: u16) -> bool {
    let attempt = async {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        s.write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nAccept: application/json\r\n\r\n").await.ok()?;
        let mut buf = Vec::new();
        (&mut s).take(64 * 1024).read_to_end(&mut buf).await.ok()?;
        let text = String::from_utf8_lossy(&buf);
        let status_ok = text.lines().next().is_some_and(|l| l.split_whitespace().nth(1) == Some("200"));
        let body = &text[text.find("\r\n\r\n").map(|i| i + 4).unwrap_or(0)..];
        let (a, b) = (body.find('{')?, body.rfind('}')?);
        let v: serde_json::Value = serde_json::from_str(&body[a..=b]).ok()?;
        Some(status_ok && v.get("status").and_then(|s| s.as_str()) == Some("ok"))
    };
    matches!(tokio::time::timeout(Duration::from_secs(2), attempt).await, Ok(Some(true)))
}

impl Llama {
    pub fn new(cfg: LlamaConfig, procs: Arc<Procs>, on_change: Arc<dyn Fn() + Send + Sync>) -> Arc<Llama> {
        Arc::new(Llama {
            inner: Mutex::new(Inner {
                state: LlmStatus::of(LlmState::Off),
                url: None,
                adapter: false,
                pid: None,
                epoch: 0,
                last_start: None,
                last_used: Instant::now(),
                err: VecDeque::new(),
                starting: None,
                kill: None,
            }),
            cfg,
            procs,
            on_change,
        })
    }

    pub fn status(&self) -> LlmStatus {
        self.inner.lock().unwrap().state.clone()
    }

    pub fn url(&self) -> Option<String> {
        self.inner.lock().unwrap().url.clone()
    }

    pub fn pid(&self) -> Option<u32> {
        self.inner.lock().unwrap().pid
    }

    /// The server that runs has the correction adapter loaded.
    pub fn adapter(&self) -> bool {
        let g = self.inner.lock().unwrap();
        g.adapter && g.pid.is_some()
    }

    /// Up and answering.
    pub fn running(&self) -> bool {
        let g = self.inner.lock().unwrap();
        g.state.state == LlmState::Ready && g.pid.is_some()
    }

    pub fn is_starting(&self) -> bool {
        self.inner.lock().unwrap().starting.is_some()
    }

    fn set(&self, s: LlmStatus) {
        self.inner.lock().unwrap().state = s;
        (self.on_change)();
    }

    /// A request used it: it stays up for a while longer.
    pub fn touch(&self) {
        self.inner.lock().unwrap().last_used = Instant::now();
    }

    /// Nothing is going on with it: not running, nothing to say.
    pub fn reset(&self) {
        {
            let g = self.inner.lock().unwrap();
            if g.pid.is_some() || g.starting.is_some() {
                return;
            }
        }
        self.set(LlmStatus::of(LlmState::Off));
    }

    /// The failure of the last start is forgotten, so that the next start need not wait out the restart gap (a person asked to try again).
    pub fn forget_failure(&self) {
        self.inner.lock().unwrap().last_start = None;
    }

    /// A state with something to say (why it is not running: turned off, too little memory); not while it runs or starts.
    pub fn note(&self, s: LlmStatus) {
        {
            let g = self.inner.lock().unwrap();
            if g.pid.is_some() || g.starting.is_some() || g.state == s {
                return;
            }
        }
        self.set(s);
    }

    /// The server's address, started when it is not running: None when it could not be (the state says why). Asked again while
    /// it starts, it waits for the same start; after a failure it is not tried again before the restart gap.
    pub async fn start(self: &Arc<Self>, o: StartOptions) -> Option<String> {
        let mut rx = {
            let mut g = self.inner.lock().unwrap();
            if g.pid.is_some()
                && let Some(u) = &g.url
            {
                return Some(u.clone());
            }
            if let Some(rx) = &g.starting {
                rx.clone()
            } else {
                if g.state.state == LlmState::Failed
                    && let Some(t) = g.last_start
                    && t.elapsed() < self.cfg.restart_gap
                {
                    return None;
                }
                g.last_start = Some(Instant::now());
                let (tx, rx) = watch::channel(None);
                g.starting = Some(rx.clone());
                let epoch = g.epoch;
                let me = self.clone();
                tokio::spawn(async move {
                    let mut url = me.launch(o.clone(), epoch).await;
                    // An adapter the server cannot load must not take the language model with it: once more without it.
                    if url.is_none() && o.adapter.is_some() && me.current(epoch) && me.status().state == LlmState::Failed {
                        crate::log::line("llama-server did not start with the sentence-correction adapter; starting it without");
                        url = me.launch(StartOptions { adapter: None, ..o }, epoch).await;
                    }
                    {
                        let mut g = me.inner.lock().unwrap();
                        // (A start that a stop has passed over leaves the slot to a newer one.)
                        if g.epoch == epoch {
                            g.starting = None;
                        }
                    }
                    let _ = tx.send(Some(url));
                });
                rx
            }
        };
        loop {
            if let Some(v) = rx.borrow().clone() {
                return v;
            }
            if rx.changed().await.is_err() {
                return rx.borrow().clone().flatten();
            }
        }
    }

    fn detail_with_err(&self, head: &str) -> String {
        let g = self.inner.lock().unwrap();
        let tail: Vec<&str> = g.err.iter().rev().take(2).rev().map(String::as_str).collect();
        if tail.is_empty() { head.to_string() } else { format!("{head}: {}", tail.join(" ")) }
    }

    fn current(&self, epoch: u64) -> bool {
        self.inner.lock().unwrap().epoch == epoch
    }

    async fn launch(self: &Arc<Self>, o: StartOptions, epoch: u64) -> Option<String> {
        {
            self.inner.lock().unwrap().err.clear();
        }
        self.set(LlmStatus::of(LlmState::Starting));
        let port = match free_port() {
            Ok(p) => p,
            Err(e) => {
                if self.current(epoch) {
                    self.set(LlmStatus::with(LlmState::Failed, format!("No free port on this computer: {e}")));
                }
                return None;
            }
        };
        if !self.current(epoch) {
            return None;
        }
        let o_adapter = o.adapter.is_some();
        let mut cmd = Command::new(&o.binary);
        cmd.args(llama_args(&o, port))
            .current_dir(o.binary.parent().unwrap_or_else(|| Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .env_clear()
            .kill_on_drop(true);
        for (k, v) in llama_env(&o.binary) {
            cmd.env(k, v);
        }
        #[cfg(windows)]
        {
            // CREATE_NO_WINDOW
            cmd.creation_flags(0x0800_0000);
        }
        // It must not outlive the host (one engine: no llama-server without it).
        procs::die_with_host(&mut cmd);
        let mut child = match procs::spawn_with_host(cmd) {
            Ok(c) => c,
            Err(e) => {
                if self.current(epoch) {
                    self.set(LlmStatus::with(LlmState::Failed, format!("The language model did not start ({e})")));
                }
                return None;
            }
        };
        let pid = child.id();
        if let Some(p) = pid {
            procs::bind_to_host(p);
            procs::guard_llama(p);
        }
        let exited: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (kill_tx, mut kill_rx) = oneshot::channel::<()>();
        {
            let mut g = self.inner.lock().unwrap();
            g.pid = pid;
            g.kill = Some(kill_tx);
        }
        if let Some(pid) = pid {
            self.procs.track(Kind::Llama, pid, &o.gguf.display().to_string());
        }
        // Its last lines of complaint, for the reason it gives when it stops.
        if let Some(stderr) = child.stderr.take() {
            let me = self.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    let l = l.trim();
                    if l.is_empty() {
                        continue;
                    }
                    let mut g = me.inner.lock().unwrap();
                    g.err.push_back(l.chars().take(300).collect());
                    while g.err.len() > 20 {
                        g.err.pop_front();
                    }
                }
            });
        }
        // Its end: noticed, and ended (SIGTERM, then SIGKILL) when told to.
        {
            let me = self.clone();
            let (exited, stopped) = (exited.clone(), stopped.clone());
            let grace = self.cfg.kill_grace;
            tokio::spawn(async move {
                let status = tokio::select! {
                    s = child.wait() => s,
                    _ = &mut kill_rx => {
                        stopped.store(true, std::sync::atomic::Ordering::SeqCst);
                        if let Some(p) = pid { procs::terminate(p); }
                        match tokio::time::timeout(grace, child.wait()).await {
                            Ok(s) => s,
                            Err(_) => { let _ = child.start_kill(); child.wait().await }
                        }
                    }
                };
                if let Some(p) = pid {
                    me.procs.untrack(p);
                }
                let how = match status {
                    Ok(s) => s.code().map_or_else(|| "a signal".to_string(), |c| format!("exit {c}")),
                    Err(e) => e.to_string(),
                };
                *exited.lock().unwrap() = Some(how.clone());
                let was_current = {
                    let mut g = me.inner.lock().unwrap();
                    if g.pid == pid {
                        g.pid = None;
                        g.url = None;
                        g.kill = None;
                        true
                    } else {
                        false
                    }
                };
                if was_current && !stopped.load(std::sync::atomic::Ordering::SeqCst) && me.status().state == LlmState::Ready {
                    let d = me.detail_with_err(&format!("The language model stopped ({how})"));
                    me.set(LlmStatus::with(LlmState::Failed, format!("{d}. It starts again in a minute.")));
                }
            });
        }
        let deadline = Instant::now() + self.cfg.load;
        let base = format!("http://127.0.0.1:{port}");
        while Instant::now() < deadline {
            if !self.current(epoch) {
                return None;
            }
            let gone = exited.lock().unwrap().clone();
            if let Some(how) = gone {
                let d = self.detail_with_err(&format!("The language model did not start ({how})"));
                self.set(LlmStatus::with(LlmState::Failed, d));
                return None;
            }
            if healthy(port).await {
                // Stopped during that answer: the process is going, and the state must not say it is ready.
                if !self.current(epoch) {
                    return None;
                }
                {
                    let mut g = self.inner.lock().unwrap();
                    if g.pid != pid {
                        return None;
                    }
                    g.url = Some(base.clone());
                    g.adapter = o_adapter;
                    g.last_used = Instant::now();
                }
                self.watch_idle(epoch, pid);
                self.set(LlmStatus::of(LlmState::Ready));
                return Some(base);
            }
            tokio::time::sleep(self.cfg.poll).await;
        }
        // It never got healthy.
        if self.current(epoch) {
            self.end_process();
            self.set(LlmStatus::with(LlmState::Failed, "The language model took too long to load"));
        }
        None
    }

    fn watch_idle(self: &Arc<Self>, epoch: u64, pid: Option<u32>) {
        let me = self.clone();
        let idle = self.cfg.idle;
        let tick = (idle / 2).clamp(Duration::from_millis(20), Duration::from_secs(60));
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(tick).await;
                let (alive, used) = {
                    let g = me.inner.lock().unwrap();
                    (g.epoch == epoch && g.pid == pid && pid.is_some(), g.last_used)
                };
                if !alive {
                    return;
                }
                if used.elapsed() >= idle {
                    me.stop(Some("Stopped after half an hour without a suggestion; it starts again when you type"), LlmState::Off);
                    return;
                }
            }
        });
    }

    /// Tells the process to end (the end is waited for by its own task).
    fn end_process(&self) {
        let kill = {
            let mut g = self.inner.lock().unwrap();
            g.pid = None;
            g.url = None;
            g.kill.take()
        };
        if let Some(k) = kill {
            let _ = k.send(());
        }
    }

    /// Stops it (by its process, never by name); `why` is what the status then says.
    pub fn stop(&self, why: Option<&str>, state: LlmState) {
        {
            let mut g = self.inner.lock().unwrap();
            g.epoch += 1;
            g.starting = None;
        }
        self.end_process();
        self.set(match why {
            Some(w) => LlmStatus::with(state, w),
            None => LlmStatus::of(state),
        });
    }

    /// Stops it for good as the host ends: the process is killed now, and nothing is announced.
    pub fn kill_now(&self) {
        let pid = {
            let mut g = self.inner.lock().unwrap();
            g.epoch += 1;
            g.starting = None;
            g.url = None;
            g.kill = None;
            g.pid.take()
        };
        if let Some(p) = pid {
            procs::kill(p);
            self.procs.untrack(p);
        }
    }
}
