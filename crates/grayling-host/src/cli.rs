//! The command line: plain words, `--help` for each, `--json` where a program would read the answer.
//!
//! Exit codes: 0 done; 1 it did not work (no host, a refusal, nothing to show, a download failed); 2 the command was not understood;
//! 3 `serve --or-fail` found another host.

use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use grayling_protocol::client::{Client, ClientError, Options};
use grayling_protocol::messages::*;
use grayling_protocol::paths::{Paths, Socket};
use serde_json::{Value, json};

use crate::host::{Host, HostOptions, StartError};
use crate::seams::Parts;
use crate::service::{End, Timings};
use crate::version;

pub const USAGE: &str = "grayling: word suggestions as you type, on this computer

  grayling status [--json]                    what the engine host is doing: set up or not, models, memory, who is connected, learning
  grayling suggest TEXT [--after TEXT] [--json]
                                              the rest of the word at the end of TEXT (starts the engine host when it is not running)
  grayling correct TEXT [--improve] [--lang CODE] [--json]
                                              the sentence TEXT corrected (preview: needs the language model; --improve rewrites it)
  grayling try [--fake]                       a text box in this terminal, to see how it feels
  grayling setup [--small-only]               download the models now, with progress
  grayling retry                              try again now after a failed download (the host does it by itself later)
  grayling settings [NAME VALUE] [--json]     show the settings, or change one
  grayling learn now|pause|stop|forget|status learn from what you write: when, and what is learnt (forget needs --yes)
  grayling keep WORD                          never offer WORD as a typo again
  grayling forget-kept                        forget the words kept as typed
  grayling http [--port 4774] [--token T|--no-token] [--origin URL]
                                              a local HTTP API for programs in other languages (docs/http-api.md)
  grayling serve [--idle-exit SECONDS] [--or-fail]
                                              run the engine host (clients start it themselves)
  grayling info                               the host's process, folders and clients, as JSON
  grayling stop [--wait] [--folder]           end the engine host (--wait: until its process has ended; --folder: Windows, then the rest of this folder's programs)
  grayling uninstall-data [--yes]             stop the host and remove Grayling's data and downloaded models
  grayling version

Every command takes --help. Exit codes: 0 done, 1 it did not work, 2 not understood.
GRAYLING_FAKE=1 runs the host with a fake brain (no models), for tests; GRAYLING=off turns word suggestions off.";

fn help_of(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "serve" => {
            "grayling serve [--idle-exit SECONDS] [--or-fail]\n\nRuns the engine host: one for each person and computer, on a local socket. Clients start it themselves; this is for\nrunning it by hand. It ends when no client has been connected for 10 minutes (--idle-exit changes that) and nothing is\nbeing learned, or on SIGTERM/Ctrl-C. When another host holds the lock this ends at once with exit code 0, or 3 with --or-fail."
        }
        "status" => {
            "grayling status [--json]\n\nWhat the engine host is doing: whether it is set up, the models, the memory it holds, who is connected, and learning.\nExit code 1 when no host is running (it does not start one). --json prints the state as the protocol says it."
        }
        "info" => "grayling info\n\nThe host's process id, folders and connected clients, as JSON. Exit code 1 when no host is running.",
        "stop" => {
            "grayling stop [--wait] [--folder]\n\nEnds the engine host (a client that still wants it starts it again). Exit code 0 also when none was running.\n  --wait    waits, up to 10 s, until the host's process has ended; exit code 1 when it has not\n  --folder  Windows, for the installer: after that, as a last resort, ends every program whose file is in the folder of this one (never this\n            program, never one of the same name in another folder, never the uninstaller), so that the folder can be replaced or removed"
        }
        "suggest" => {
            "grayling suggest TEXT [--after TEXT] [--json] [--wait SECONDS]\n\nThe rest of the word at the end of TEXT, then the next word. Starts the host when it is not running, and waits up to\n--wait seconds (60) for it to be set up and loaded. Exit code 1 when there is nothing to show.\n--json prints the whole answer."
        }
        "correct" => {
            "grayling correct TEXT [--improve] [--lang CODE] [--json] [--wait SECONDS]\n\nThe sentence TEXT with its mistakes fixed (a preview: it needs the language model with the sentence-correction adapter), each change kept\nonly when the model is sure of it; --improve gives a clearer rewrite instead. TEXT is one sentence of at most 400 characters; --lang\nis its language (en, el, de-AT) when you know it. Prints the corrected sentence; exit code 1 when there is nothing to fix or no answer\n(the reason goes to stderr). --json prints the whole answer."
        }
        "retry" => {
            "grayling retry\n\nTry again now, when a download or the language model failed: the host forgets the failures it was waiting out (it tries again\nby itself later, after 10 minutes and then twice as long each time), and set-up and the language model's download start at\nonce. A download goes on from the part that is there. Starts the host when it is not running."
        }
        "setup" => {
            "grayling setup [--small-only]\n\nDownloads what word suggestions need, now, with a progress line: the small model (about 0.3 GB), and unless --small-only\nor the language model is off in the settings, llama.cpp and the language model (about 0.9 GB more). What an earlier Hydor\nleft on this computer is linked in instead of downloaded. Nothing is downloaded by the host itself."
        }
        "settings" => {
            "grayling settings [NAME VALUE] [--json]\n\nWithout arguments, the settings (shared by every program that uses Grayling). With a name and a value, changes one:\n  llm auto|on|off          the language model beside the small one\n  quant q8|q4              its size\n  threads 0-32             threads for suggestions (0: chosen from the cores)\n  personalise true|false   learn from what you write\n  schedule nightly|weekly|manual\n  user_weight 1-16         how much more your own words count\n  train_threads 0-64\n  train_gpu true|false\n  mirror ADDRESS           where downloads come from: an https:// mirror of Hugging Face, or none (huggingface.co); files are checked either way"
        }
        "learn" => {
            "grayling learn now|pause|stop|forget|status [--yes] [--json]\n\n  now      learn now (a paused run goes on)\n  pause    stop where it is; what was learnt so far is kept\n  stop     end the run and drop what it learnt so far\n  forget   delete the personal model (asks; --yes does not)\n  status   what is being learnt, and when it was last"
        }
        "keep" => "grayling keep WORD\n\nKeeps WORD as typed: it is never offered as a typo again, to any program.",
        "forget-kept" => "grayling forget-kept\n\nForgets the words kept as typed.",
        "http" => {
            "grayling http [--port 4774] [--token TOKEN | --no-token] [--origin URL]\n\nA small HTTP/1.1 server on 127.0.0.1 only, for programs in other languages (docs/http-api.md):\n  POST /v1/suggest   the request as JSON: 200 with the answer, 204 when there is none\n  POST /v1/warm   POST /v1/retry   GET /v1/state   PUT /v1/settings   POST /v1/usage   POST /v1/keep   GET /v1/openapi.json\nThe token is printed at start and kept in <data>/http-token (0600); send it as `Authorization: Bearer TOKEN`.\n--no-token turns that off (anything on this computer that can reach the port may then ask). --origin URL lets a web page\nof that origin read the answers (CORS); without it none can. --port 0 takes a free port."
        }
        "try" => {
            "grayling try [--fake]\n\nA one-line text box in this terminal, with the suggestions as the app shows them: grey text after the cursor, Tab takes it,\n→ takes the word and the next, Esc hides it, and a word typed wrong is underlined with the fix in a line below. Shows the\ntime of each suggestion. Ctrl+C ends. --fake uses the fake brain (no models)."
        }
        "uninstall-data" => {
            "grayling uninstall-data [--yes]\n\nStops the engine host and removes Grayling's data folder (settings, counts, the personal model) and its cache of downloaded\nmodels. Asks first; --yes does not. Programs that use Grayling keep their own settings."
        }
        "version" => "grayling version\n\nThe version of this program and of the protocol it speaks.",
        _ => return None,
    })
}

pub fn main() -> ExitCode {
    // A copy of this program named `llama-server` is the stand-in for it in end-to-end tests (docs/host.md; the host starts it with a short environment, so only the name tells).
    if crate::fake::is_llama_standin() {
        return crate::fake::llama_standin(std::env::args().skip(1).collect());
    }
    run(std::env::args().skip(1).collect())
}

pub fn run(args: Vec<String>) -> ExitCode {
    let rest = args.get(1..).unwrap_or(&[]);
    let cmd = args.first().map(String::as_str);
    // `fetch` is the child the host's downloads run in (hidden): its stdin and stdout are a protocol, nothing else may be printed.
    // `__llama-guard HOST LLAMA` (hidden): ends the llama-server when the host has gone, where the kernel does not (macOS).
    if cmd == Some("__llama-guard") {
        let n = |i: usize| rest.get(i).and_then(|s| s.parse::<u32>().ok());
        return match (n(0), n(1)) {
            (Some(h), Some(l)) => {
                let code = crate::procs::run_llama_guard(h, l, Duration::from_millis(500));
                if code == 0 { ExitCode::SUCCESS } else { ExitCode::from(1) }
            }
            _ => ExitCode::from(2),
        };
    }
    if cmd == Some("fetch") {
        return grayling_fetch::run_fetch(std::io::stdin(), std::io::stdout());
    }
    if let Some(c) = cmd
        && rest.iter().any(|a| a == "--help" || a == "-h")
        && let Some(h) = help_of(c)
    {
        println!("{h}");
        return ExitCode::SUCCESS;
    }
    match cmd {
        Some("serve") => serve(rest),
        Some("status") => status(rest),
        Some("info") => info(rest),
        Some("stop") => stop(rest),
        Some("suggest") => suggest(rest),
        Some("correct") => correct(rest),
        Some("retry") => retry(rest),
        Some("setup") => setup(rest),
        Some("settings") => settings(rest),
        Some("learn") => learn(rest),
        Some("keep") => keep(rest),
        Some("forget-kept") => forget_kept(rest),
        Some("uninstall-data") => uninstall_data(rest),
        Some("http") => crate::http::run(rest),
        Some("try") => crate::tryit::run(rest),
        Some("version" | "--version" | "-V") => {
            println!("grayling {} (protocol {})", version(), PROTOCOL);
            ExitCode::SUCCESS
        }
        None | Some("help" | "--help" | "-h") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("grayling: not a command: {other}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

// ---- reading arguments --------------------------------------------------------------------------------------------------------

/// The arguments of one command: flags and options are taken out by name, what is left over is the command's own words.
struct Args(Vec<String>);

impl Args {
    fn new(rest: &[String]) -> Args {
        Args(rest.to_vec())
    }

    fn flag(&mut self, name: &str) -> bool {
        let n = self.0.len();
        self.0.retain(|a| a != name);
        self.0.len() != n
    }

    /// `--name VALUE`; Err when the value is missing.
    fn option(&mut self, name: &str) -> Result<Option<String>, String> {
        match self.0.iter().position(|a| a == name) {
            None => Ok(None),
            Some(i) if i + 1 < self.0.len() => {
                let v = self.0.remove(i + 1);
                self.0.remove(i);
                Ok(Some(v))
            }
            Some(_) => Err(format!("{name} needs a value")),
        }
    }

    /// The words left: an error for anything that looks like an option that was not asked for.
    fn words(self) -> Result<Vec<String>, String> {
        match self
            .0
            .iter()
            .find(|a| a.starts_with("--") || (a.starts_with('-') && a.len() > 1 && !a.chars().nth(1).is_some_and(|c| c.is_ascii_digit())))
        {
            Some(bad) => Err(format!("not understood: {bad}")),
            None => Ok(self.0),
        }
    }
}

fn usage_error(cmd: &str, why: &str) -> ExitCode {
    eprintln!("grayling {cmd}: {why}\n(grayling {cmd} --help says how)");
    ExitCode::from(2)
}

// ---- serve --------------------------------------------------------------------------------------------------------------

fn serve(rest: &[String]) -> ExitCode {
    let mut a = Args::new(rest);
    let or_fail = a.flag("--or-fail");
    let idle = match a.option("--idle-exit") {
        Ok(None) => None,
        Ok(Some(v)) => match v.parse::<f64>().ok().filter(|v| *v >= 0.0 && v.is_finite()) {
            Some(s) => Some(s),
            None => return usage_error("serve", "--idle-exit needs a number of seconds"),
        },
        Err(e) => return usage_error("serve", &e),
    };
    if let Err(e) = a.words() {
        return usage_error("serve", &e);
    }
    let paths = match Paths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("grayling serve: {e}");
            return ExitCode::from(1);
        }
    };
    let mut timings = Timings::from_env();
    if let Some(s) = idle {
        timings.idle_exit = Duration::from_secs_f64(s);
    }
    let off = std::env::var("GRAYLING").is_ok_and(|v| v.eq_ignore_ascii_case("off"));
    process_setup();
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("grayling serve: {e}");
            return ExitCode::from(1);
        }
    };
    rt.block_on(async move {
        let opts = HostOptions { paths: paths.clone(), version: version(), off, timings, parts: Parts::standard(&paths) };
        let host = match Host::start(opts).await {
            Ok(h) => h,
            // Another host has the lock: it serves. That is not a failure (unless it was asked to be).
            Err(StartError::Busy) => return if or_fail { ExitCode::from(3) } else { ExitCode::SUCCESS },
            Err(StartError::Io(e)) => {
                eprintln!("grayling serve: {e}");
                return ExitCode::from(1);
            }
        };
        let svc = host.service.clone();
        tokio::spawn(async move {
            wait_for_signal().await;
            svc.begin_end(End::Signal);
        });
        host.run().await;
        ExitCode::SUCCESS
    })
}

#[cfg(unix)]
async fn wait_for_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut term), Ok(mut int)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) else {
        return std::future::pending().await;
    };
    tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
}

#[cfg(not(unix))]
async fn wait_for_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

/// Files made by this program and its children are private to the person; a hangup of the terminal that started the host by hand does
/// not end it (it ends by `stop`, by SIGTERM, or when it is idle).
#[allow(unsafe_code)]
fn process_setup() {
    #[cfg(unix)]
    // SAFETY: umask only sets this process's file creation mask; SIG_IGN for SIGHUP is a plain disposition.
    unsafe {
        libc::umask(0o077);
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
}

// ---- the clients --------------------------------------------------------------------------------------------------------

pub fn options() -> Options {
    let mut o = Options::new("cli", &version());
    o.program = std::env::current_exe().ok();
    o.engine = version();
    o
}

fn connect() -> Result<Client, ExitCode> {
    Client::connect(&options(), |_| {}).map_err(|e| {
        eprintln!("grayling: {e}");
        ExitCode::from(1)
    })
}

fn fail(e: ClientError) -> ExitCode {
    eprintln!("grayling: {e}");
    ExitCode::from(1)
}

fn name_of<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// "3 minutes ago", "in 2 hours".
pub fn when(at: u64, now: u64) -> String {
    let (secs, past) = if at <= now { ((now - at) / 1000, true) } else { ((at - now) / 1000, false) };
    let (n, unit) = match secs {
        0..=59 => return if past { "just now".into() } else { "in a moment".into() },
        60..=3599 => (secs / 60, "minute"),
        3600..=86_399 => (secs / 3600, "hour"),
        _ => (secs / 86_400, "day"),
    };
    let s = if n == 1 { "" } else { "s" };
    if past { format!("{n} {unit}{s} ago") } else { format!("in {n} {unit}{s}") }
}

fn mb(n: u64) -> String {
    if n >= 1024 { format!("{:.1} GB", n as f64 / 1024.0) } else { format!("{n} MB") }
}

fn big(n: u64) -> String {
    match n {
        0..=9_999 => n.to_string(),
        10_000..=999_999 => format!("{:.0}k", n as f64 / 1000.0),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

// ---- status -------------------------------------------------------------------------------------------------------------

/// The human-readable text of `status` (separate for tests): the state, the models, the memory the host holds, who is connected, learning.
pub fn status_text(st: &StateAnswer, info: &Info, llama_mb: Option<(u64, u64)>, now: u64) -> String {
    let s = &st.status;
    let mut out = String::new();
    let state = name_of(&s.state);
    let set_up = matches!(s.state, State::Ready | State::Starting);
    out += &format!(
        "Grayling {} is {}{}\n",
        s.engine,
        state.replace('-', " "),
        s.detail.as_ref().map(|d| format!(": {d}")).unwrap_or_default()
    );
    out += &format!(
        "Set up:          {}\n",
        match s.state {
            State::Ready | State::Starting => "yes".to_string(),
            State::Waiting => "not yet (it sets itself up the first time it is used, or run: grayling setup)".to_string(),
            State::SettingUp => "in progress".to_string(),
            State::Failed => "no (it failed, see above)".to_string(),
            State::Off => "off".to_string(),
        }
    );
    let personal = if s.model.kind == "personal" {
        let mut t = "a personal model".to_string();
        if let Some(at) = s.model.trained_at {
            t += &format!(", learnt {}", when(at, now));
        }
        if let Some(n) = s.model.tokens {
            t += &format!(", from {} words and word parts", big(n));
        }
        t
    } else {
        "the published model".to_string()
    };
    out += &format!("Small model:     {personal}\n");
    let llm = &s.llm;
    out += &format!("Language model:  {}{}\n", name_of(&llm.state), llm.detail.as_ref().map(|d| format!(" ({d})")).unwrap_or_default());
    let mut mem = vec![format!("engine host {}", info.worker_mb.map(mb).unwrap_or_else(|| "unknown".into()))];
    if let Some(pid) = info.llama_pid {
        mem.push(match llama_mb {
            Some((anon, file)) => format!(
                "language model server {} ({} in memory of its own, {} files mapped; pid {pid})",
                mb(anon + file),
                mb(anon),
                mb(file)
            ),
            None => format!("language model server (pid {pid})"),
        });
    }
    out += &format!("Memory:          {}\n", mem.join(", "));
    let clients: Vec<String> = info
        .clients
        .iter()
        .map(|c| {
            format!(
                "{}{} {} (since {})",
                c.client,
                if c.instance.is_empty() { String::new() } else { format!("/{}", c.instance) },
                c.version,
                when(c.since, now)
            )
        })
        .collect();
    out += &format!("Connected:       {}\n", if clients.is_empty() { "nobody".to_string() } else { clients.join(", ") });
    let t = &s.training;
    let mut learning = name_of(&t.state);
    if let Some(p) = &t.progress {
        learning += &format!(" ({} of {})", p.done, p.total);
    }
    if let Some(d) = &t.device {
        learning += &format!(" on {}{}", d.kind, d.name.as_ref().map(|n| format!(" ({n})")).unwrap_or_default());
    }
    if let Some(at) = t.last_at {
        learning += &format!(", last {}", when(at, now));
    }
    if let Some(at) = t.next {
        learning += &format!(", next {}", when(at, now));
    }
    if let Some(d) = &t.detail {
        learning += &format!(" - {d}");
    }
    out += &format!("Learning:        {learning}\n");
    if let Some(r) = &s.stats {
        out += &format!(
            "Suggestions:     {} answered{}{}\n",
            r.requests,
            r.p50_ms.map(|p| format!(", median {p} ms")).unwrap_or_default(),
            r.p90_ms.map(|p| format!(", 90% within {p} ms")).unwrap_or_default()
        );
    }
    out += &format!("Kept as typed:   {} words\n", s.kept);
    let _ = set_up;
    out
}

fn status(rest: &[String]) -> ExitCode {
    let mut a = Args::new(rest);
    let json = a.flag("--json");
    if let Err(e) = a.words() {
        return usage_error("status", &e);
    }
    let c = match connect() {
        Ok(c) => c,
        Err(e) => return e,
    };
    let st = match c.state() {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&st).unwrap_or_default());
        return ExitCode::SUCCESS;
    }
    let info = match c.info() {
        Ok(i) => i,
        Err(e) => return fail(e),
    };
    let llama = info.llama_pid.and_then(crate::memory::rss_parts_mb);
    print!("{}", status_text(&st, &info, llama, now_ms()));
    ExitCode::SUCCESS
}

fn info(rest: &[String]) -> ExitCode {
    if let Err(e) = Args::new(rest).words() {
        return usage_error("info", &e);
    }
    let c = match connect() {
        Ok(c) => c,
        Err(e) => return e,
    };
    match c.info() {
        Ok(i) => {
            println!("{}", serde_json::to_string_pretty(&i).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(e) => fail(e),
    }
}

fn stop(rest: &[String]) -> ExitCode {
    let mut a = Args::new(rest);
    let wait = a.flag("--wait");
    let folder = a.flag("--folder");
    if let Err(e) = a.words() {
        return usage_error("stop", &e);
    }
    if folder && !cfg!(windows) {
        return usage_error("stop", "--folder is for Windows");
    }
    let pid = match stop_host_pid() {
        Ok(Some(pid)) => {
            println!("Stopped.");
            Some(pid)
        }
        Ok(None) => {
            println!("The engine host is not running.");
            None
        }
        Err(e) => return fail(e),
    };
    let mut ended = true;
    if (wait || folder)
        && let Some(pid) = pid.filter(|p| *p != 0)
    {
        ended = wait_ended(pid, Duration::from_secs(10));
        if !ended {
            eprintln!("grayling stop: the host (process {pid}) is still running after 10 s");
        }
    }
    #[cfg(windows)]
    if folder {
        ended = end_folder_programs() && ended;
    }
    if ended { ExitCode::SUCCESS } else { ExitCode::from(1) }
}

/// Whether the process has ended within `limit`.
fn wait_ended(pid: u32, limit: Duration) -> bool {
    #[cfg(windows)]
    {
        grayling_protocol::winproc::wait_gone(&[pid], limit)
    }
    #[cfg(unix)]
    {
        let t0 = std::time::Instant::now();
        loop {
            #[allow(unsafe_code)]
            // SAFETY: signal 0 only asks whether the process exists.
            let exists = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
            // (A host that has ended and is not yet collected by its parent is a zombie: gone.)
            let alive = exists && !std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z"));
            if !alive {
                return true;
            }
            if t0.elapsed() >= limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Windows, as a last resort: ends the programs whose file is in the folder of this one (the app, a second host, a llama.cpp server beside them), but not this
/// program, not the uninstaller, and not a program of the same name in another folder. True when none is left.
#[cfg(windows)]
fn end_folder_programs() -> bool {
    use grayling_protocol::winproc;
    let Some(folder) = std::env::current_exe().ok().and_then(|p| p.parent().map(|f| f.to_path_buf())) else {
        eprintln!("grayling stop: this program's folder is not known");
        return false;
    };
    let left = winproc::others_in_folder(&folder, &["uninstall.exe"]);
    for (pid, img) in &left {
        println!("Ending {} (process {pid})", img.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
        winproc::terminate(*pid);
    }
    let pids: Vec<u32> = left.iter().map(|(p, _)| *p).collect();
    winproc::wait_gone(&pids, Duration::from_secs(3))
}

/// Ends the host when one runs: Ok(true) when it was running (and has ended, or was asked to), Ok(false) when none was.
fn stop_host() -> Result<bool, ClientError> {
    stop_host_pid().map(|p| p.is_some())
}

/// The same, with the process id of the host that was asked to end (0 when it did not say).
fn stop_host_pid() -> Result<Option<u32>, ClientError> {
    let c = match Client::connect(&options(), |_| {}) {
        Ok(c) => c,
        Err(_) => return Ok(None),
    };
    let pid = c.info().ok().map(|i| i.pid);
    let (tx, rx) = std::sync::mpsc::channel();
    c.on_close(move || {
        let _ = tx.send(());
    });
    c.stop()?;
    // It ends within a few seconds: the connection closing is the sign.
    let _ = rx.recv_timeout(Duration::from_secs(10));
    Ok(Some(pid.unwrap_or(0)))
}

// ---- suggest ------------------------------------------------------------------------------------------------------------

fn suggest(rest: &[String]) -> ExitCode {
    let mut a = Args::new(rest);
    let json = a.flag("--json");
    let after = match a.option("--after") {
        Ok(v) => v,
        Err(e) => return usage_error("suggest", &e),
    };
    let wait = match a.option("--wait") {
        Ok(Some(v)) => match v.parse::<f64>().ok().filter(|v| *v >= 0.0 && v.is_finite()) {
            Some(w) => w,
            None => return usage_error("suggest", "--wait needs a number of seconds"),
        },
        Ok(None) => 60.0,
        Err(e) => return usage_error("suggest", &e),
    };
    let words = match a.words() {
        Ok(w) => w,
        Err(e) => return usage_error("suggest", &e),
    };
    let [text] = words.as_slice() else { return usage_error("suggest", "give the text before the caret, as one argument") };
    let c = match Client::connect_or_start(&options(), |_| {}) {
        Ok(c) => c,
        Err(e) => return fail(e),
    };
    let req = SuggestRequest { text: text.clone(), after, fix: true, precision: Some(0.2), tab: Some("cli".into()), ..Default::default() };
    // The first request starts the set-up and the loading: it is asked again until it is answered.
    let deadline = Instant::now() + Duration::from_secs_f64(wait);
    loop {
        match c.suggest(&req) {
            Ok(Suggestion::Answer(a)) => {
                if json {
                    println!("{}", serde_json::to_string(&*a).unwrap_or_default());
                } else if a.show {
                    println!("{}{}", a.word, if a.show_next { a.next.as_str() } else { "" });
                }
                return if a.show { ExitCode::SUCCESS } else { ExitCode::from(1) };
            }
            Ok(Suggestion::None(why)) if why == "starting" && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(400)),
            Ok(Suggestion::None(why)) => {
                if json {
                    println!("{}", json!({ "none": why }));
                } else {
                    eprintln!("no suggestion: {why}{}", if why == "starting" { " (still starting; try again)" } else { "" });
                }
                return ExitCode::from(1);
            }
            Err(e) => return fail(e),
        }
    }
}

// ---- correct ------------------------------------------------------------------------------------------------------------

fn correct(rest: &[String]) -> ExitCode {
    let mut a = Args::new(rest);
    let json = a.flag("--json");
    let improve = a.flag("--improve");
    let lang = match a.option("--lang") {
        Ok(v) => v,
        Err(e) => return usage_error("correct", &e),
    };
    let wait = match a.option("--wait") {
        Ok(Some(v)) => match v.parse::<f64>().ok().filter(|v| *v >= 0.0 && v.is_finite()) {
            Some(w) => w,
            None => return usage_error("correct", "--wait needs a number of seconds"),
        },
        Ok(None) => 60.0,
        Err(e) => return usage_error("correct", &e),
    };
    let words = match a.words() {
        Ok(w) => w,
        Err(e) => return usage_error("correct", &e),
    };
    let [text] = words.as_slice() else { return usage_error("correct", "give the sentence, as one argument") };
    let c = match Client::connect_or_start(&options(), |_| {}) {
        Ok(c) => c,
        Err(e) => return fail(e),
    };
    let req = CorrectRequest {
        text: text.clone(),
        mode: if improve { CorrectMode::Improve } else { CorrectMode::Fix },
        lang,
        tab: Some("cli".into()),
        ..Default::default()
    };
    // The first request starts the set-up, the loading and the language model: it is asked again until it is answered.
    let deadline = Instant::now() + Duration::from_secs_f64(wait);
    loop {
        match c.correct(&req) {
            Ok(Corrected::Correction(r)) => {
                if json {
                    println!("{}", serde_json::to_string(&*r).unwrap_or_default());
                } else {
                    println!("{}", r.text);
                }
                return ExitCode::SUCCESS;
            }
            Ok(Corrected::None(why)) if why == "starting" && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(500)),
            Ok(Corrected::None(why)) => {
                if json {
                    println!("{}", json!({ "none": why }));
                } else {
                    eprintln!("no correction: {why}{}", if why == "starting" { " (still starting; try again)" } else { "" });
                }
                return ExitCode::from(1);
            }
            Err(e) => return fail(e),
        }
    }
}

// ---- setup --------------------------------------------------------------------------------------------------------------

fn setup(rest: &[String]) -> ExitCode {
    let mut a = Args::new(rest);
    let small_only = a.flag("--small-only");
    if let Err(e) = a.words() {
        return usage_error("setup", &e);
    }
    if crate::fake::wanted() {
        println!("Nothing to set up with GRAYLING_FAKE.");
        return ExitCode::SUCCESS;
    }
    let paths = match Paths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("grayling setup: {e}");
            return ExitCode::from(1);
        }
    };
    let fetch = crate::setup::fetcher(&paths.data, &paths.cache);
    let real = std::sync::Arc::new(crate::setup::RealSetup::new(fetch.clone()));
    let store = crate::store::FileStore::new(&paths.data, real.clone());
    let s = crate::seams::Store::settings(&*store);
    let tty = std::io::stderr().is_terminal();
    let last = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let report = {
        let last = last.clone();
        move |line: &str| {
            let mut l = last.lock().unwrap();
            if *l == line {
                return;
            }
            *l = line.to_string();
            if tty {
                eprint!("\r\x1b[2K{line}");
            } else {
                eprintln!("{line}");
            }
            let _ = std::io::stderr().flush();
        }
    };
    let end_line = || {
        if tty && !last.lock().unwrap().is_empty() {
            eprintln!();
        }
        last.lock().unwrap().clear();
    };
    let cancel = grayling_fetch::Cancel::new();
    let with_llm = !small_only && s.llm != LlmMode::Off && fetch.llama_unavailable().is_none();
    let mb_of = |b: u64| b >> 20;
    let missing = fetch.download_bytes(with_llm.then(|| crate::setup::quant_of(s.quant)));
    if missing == 0 {
        println!("Everything is there already.");
    } else {
        println!(
            "Setting up: about {} MB{} (what an earlier Hydor left on this computer is linked in, not downloaded again).",
            mb_of(missing),
            if with_llm { "" } else { ", the small model only" }
        );
    }
    let r = fetch
        .prepare_release(report.clone(), &cancel)
        .and_then(|()| if with_llm { fetch.prepare_llama(report.clone(), &cancel) } else { Ok(()) })
        .and_then(|()| if with_llm { fetch.prepare_gguf(crate::setup::quant_of(s.quant), report.clone(), &cancel) } else { Ok(()) });
    end_line();
    if let Err(e) = r {
        eprintln!("grayling setup: {e}");
        return ExitCode::from(1);
    }
    // Setting up is wanting suggestions: learning is scheduled from now on.
    crate::seams::Store::mark_used(&*store, now_ms());
    // A host that runs is told (it was waiting).
    if let Ok(c) = Client::connect(&options(), |_| {}) {
        let _ = c.warm();
    }
    println!("Set up: the small model{}.", if with_llm { ", llama.cpp and the language model" } else { "" });
    ExitCode::SUCCESS
}

// ---- retry --------------------------------------------------------------------------------------------------------------

fn retry(rest: &[String]) -> ExitCode {
    match Args::new(rest).words() {
        Ok(w) if w.is_empty() => {}
        Ok(_) => return usage_error("retry", "it takes no arguments"),
        Err(e) => return usage_error("retry", &e),
    }
    let c = match Client::connect_or_start(&options(), |_| {}) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("grayling: {e}");
            return ExitCode::from(1);
        }
    };
    match c.retry() {
        Ok(st) => {
            let line = |what: &str, state: String, detail: &Option<String>| {
                println!("{what}: {state}{}", detail.as_deref().filter(|d| !d.is_empty()).map(|d| format!(" ({d})")).unwrap_or_default());
            };
            println!("Trying again now.");
            line("Word suggestions", name_of(&st.status.state), &st.status.detail);
            line("Language model", name_of(&st.status.llm.state), &st.status.llm.detail);
            ExitCode::SUCCESS
        }
        Err(e) => fail(e),
    }
}

// ---- settings -----------------------------------------------------------------------------------------------------------

fn settings(rest: &[String]) -> ExitCode {
    let mut a = Args::new(rest);
    let json = a.flag("--json");
    let words = match a.words() {
        Ok(w) => w,
        Err(e) => return usage_error("settings", &e),
    };
    let c = match connect() {
        Ok(c) => c,
        Err(e) => return e,
    };
    match words.as_slice() {
        [] => match c.state() {
            Ok(st) => {
                print_settings(&st.settings, json);
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
        [name, value] => {
            // `true`, `4` and `"q4"` are JSON; anything else is text.
            let v = serde_json::from_str::<Value>(value).unwrap_or_else(|_| Value::String(value.clone()));
            match c.set(json!({ name.as_str(): v })) {
                Ok(st) => {
                    print_settings(&st.settings, json);
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        _ => usage_error("settings", "give a name and a value, or nothing"),
    }
}

fn print_settings(s: &Settings, json: bool) {
    if json {
        println!("{}", serde_json::to_string_pretty(s).unwrap_or_default());
        return;
    }
    if let Value::Object(m) = serde_json::to_value(s).unwrap_or_default() {
        let width = m.keys().map(|k| k.len()).max().unwrap_or(0);
        for (k, v) in m {
            let text = match &v {
                Value::String(t) => t.clone(),
                other => other.to_string(),
            };
            println!("{k:<width$}  {text}");
        }
    }
}

// ---- learn, keep --------------------------------------------------------------------------------------------------------

fn confirm(question: &str, yes: bool) -> bool {
    if yes {
        return true;
    }
    if !std::io::stdin().is_terminal() {
        eprintln!("{question} Not asked (no terminal): add --yes to do it.");
        return false;
    }
    eprint!("{question} Type yes to go on: ");
    let _ = std::io::stderr().flush();
    let mut l = String::new();
    std::io::stdin().read_line(&mut l).is_ok() && l.trim().eq_ignore_ascii_case("yes")
}

fn learn(rest: &[String]) -> ExitCode {
    let mut a = Args::new(rest);
    let json = a.flag("--json");
    let yes = a.flag("--yes");
    let words = match a.words() {
        Ok(w) => w,
        Err(e) => return usage_error("learn", &e),
    };
    let action = match words.as_slice() {
        [w] if w == "now" => Some(LearnAction::Now),
        [w] if w == "pause" => Some(LearnAction::Pause),
        [w] if w == "stop" => Some(LearnAction::Stop),
        [w] if w == "forget" => Some(LearnAction::Forget),
        [w] if w == "status" => None,
        _ => return usage_error("learn", "now, pause, stop, forget or status"),
    };
    if action == Some(LearnAction::Forget) && !confirm("This deletes the personal model: suggestions go back to the published model.", yes)
    {
        return ExitCode::from(1);
    }
    let c = match connect() {
        Ok(c) => c,
        Err(e) => return e,
    };
    let st = match action {
        None => c.state(),
        Some(a) => c.learn(a),
    };
    match st {
        Ok(st) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&st.status.training).unwrap_or_default());
            } else {
                let t = &st.status.training;
                let mut line = name_of(&t.state);
                if let Some(p) = &t.progress {
                    line += &format!(" ({} of {})", p.done, p.total);
                }
                if let Some(at) = t.last_at {
                    line += &format!(", last {}", when(at, now_ms()));
                }
                if let Some(at) = t.next {
                    line += &format!(", next {}", when(at, now_ms()));
                }
                if let Some(d) = &t.detail {
                    line += &format!(": {d}");
                }
                println!("Learning: {line}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => fail(e),
    }
}

fn keep(rest: &[String]) -> ExitCode {
    let words = match Args::new(rest).words() {
        Ok(w) => w,
        Err(e) => return usage_error("keep", &e),
    };
    let [word] = words.as_slice() else { return usage_error("keep", "give one word") };
    let c = match connect() {
        Ok(c) => c,
        Err(e) => return e,
    };
    match c.keep(word) {
        Ok(n) => {
            println!("Kept: {n} words are kept as typed.");
            ExitCode::SUCCESS
        }
        Err(e) => fail(e),
    }
}

fn forget_kept(rest: &[String]) -> ExitCode {
    if let Err(e) = Args::new(rest).words() {
        return usage_error("forget-kept", &e);
    }
    let c = match connect() {
        Ok(c) => c,
        Err(e) => return e,
    };
    match c.request("kept.forget", Value::Null) {
        Ok(_) => {
            println!("Forgotten: no word is kept as typed.");
            ExitCode::SUCCESS
        }
        Err(e) => fail(e),
    }
}

// ---- uninstall-data -----------------------------------------------------------------------------------------------------

/// The folders `uninstall-data` removes: the data folder, the cache of downloaded models, and the folder of the socket when it is
/// Grayling's own (`/tmp/grayling-<uid>-…`, or `$XDG_RUNTIME_DIR/grayling`).
pub fn data_folders(paths: &Paths) -> Vec<std::path::PathBuf> {
    let mut v = vec![paths.data.clone()];
    if !paths.cache.starts_with(&paths.data) {
        v.push(paths.cache.clone());
    }
    if let Socket::Unix(p) = &paths.socket
        && let Some(d) = p.parent()
        && !d.starts_with(&paths.data)
        && d.file_name().is_some_and(|n| n.to_string_lossy().starts_with("grayling"))
    {
        v.push(d.to_path_buf());
    }
    v
}

/// Whether a folder looks like Grayling's (so that `GRAYLING_HOME=/` or a mistake can never remove another): it holds what the host or
/// its set-up writes, or is empty.
fn looks_like_graylings(dir: &std::path::Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    let names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.is_empty()
        || names.iter().any(|n| {
            matches!(
                n.as_str(),
                "engine.lock"
                    | "engine.json"
                    | "engine.sock"
                    | "settings.json"
                    | "host.log"
                    | "kept.json"
                    | "clients"
                    | "used.json"
                    | "personal"
                    | "downloads"
            ) || n.starts_with("suggest-49m-")
                || n.starts_with("qwen3.5-0.8b-base-")
        })
}

fn folder_size(p: &std::path::Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => folder_size(&e.path()),
            Ok(_) => e.metadata().map(|m| m.len()).unwrap_or(0),
            Err(_) => 0,
        })
        .sum()
}

fn uninstall_data(rest: &[String]) -> ExitCode {
    let mut a = Args::new(rest);
    let yes = a.flag("--yes");
    if let Err(e) = a.words() {
        return usage_error("uninstall-data", &e);
    }
    let paths = match Paths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("grayling uninstall-data: {e}");
            return ExitCode::from(1);
        }
    };
    let folders: Vec<_> = data_folders(&paths).into_iter().filter(|f| f.exists()).collect();
    if folders.is_empty() {
        println!("Nothing to remove.");
        return ExitCode::SUCCESS;
    }
    for f in &folders {
        if !looks_like_graylings(f) {
            eprintln!("grayling uninstall-data: {} does not look like Grayling's folder; not removing it", f.display());
            return ExitCode::from(1);
        }
    }
    println!("This removes:");
    for f in &folders {
        println!("  {} ({})", f.display(), mb(folder_size(f) >> 20));
    }
    if !confirm("Settings, counts, the personal model and the downloaded models go with them.", yes) {
        println!("Nothing was removed.");
        return ExitCode::from(1);
    }
    if let Err(e) = stop_host() {
        eprintln!("grayling uninstall-data: the engine host would not stop: {e}");
        return ExitCode::from(1);
    }
    // The host, its language model server and a learning run end with it; a moment for the files to be let go of (Windows).
    let mut failed = false;
    for f in &folders {
        let mut r = std::fs::remove_dir_all(f);
        for _ in 0..20 {
            if r.is_ok() || !f.exists() {
                r = Ok(());
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
            r = std::fs::remove_dir_all(f);
        }
        match r {
            Ok(()) => println!("Removed {}", f.display()),
            Err(e) => {
                eprintln!("grayling uninstall-data: could not remove {}: {e}", f.display());
                failed = true;
            }
        }
    }
    if failed { ExitCode::from(1) } else { ExitCode::SUCCESS }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_said_in_words() {
        let now = 10_000_000_000;
        assert_eq!(when(now - 5_000, now), "just now");
        assert_eq!(when(now - 60_000, now), "1 minute ago");
        assert_eq!(when(now - 3 * 3_600_000, now), "3 hours ago");
        assert_eq!(when(now + 2 * 86_400_000, now), "in 2 days");
    }

    #[test]
    fn arguments_are_taken_out_by_name() {
        let mut a = Args::new(&["x".into(), "--json".into(), "--after".into(), "y".into()]);
        assert!(a.flag("--json"));
        assert_eq!(a.option("--after").unwrap(), Some("y".into()));
        assert_eq!(a.words().unwrap(), vec!["x".to_string()]);
        assert!(Args::new(&["--nope".into()]).words().is_err());
        assert!(Args::new(&["--after".into()]).option("--after").is_err());
        // A negative number is a word.
        assert_eq!(Args::new(&["-3".into()]).words().unwrap(), vec!["-3".to_string()]);
    }

    #[test]
    fn the_status_says_it_in_words() {
        let st = StateAnswer {
            settings: Settings::default(),
            status: Status {
                state: State::Ready,
                detail: None,
                setup: None,
                memory: None,
                llm: LlmStatus::with(LlmState::Off, "Turned off in the settings"),
                correct: None,
                model: ModelStatus {
                    kind: "personal".into(),
                    trained_at: Some(10_000_000_000 - 86_400_000),
                    tokens: Some(2_500_000),
                    languages: None,
                },
                training: TrainingStatus { state: TrainState::Idle, last_at: Some(10_000_000_000 - 3_600_000), ..TrainingStatus::idle() },
                stats: Some(Stats { requests: 12, p50_ms: Some(30), p90_ms: Some(48) }),
                usage: Usage::default(),
                thresholds: Thresholds::default(),
                kept: 2,
                engine: "0.1.0".into(),
            },
        };
        let info = Info {
            pid: 1,
            engine: "0.1.0".into(),
            data: "/d".into(),
            cache: "/c".into(),
            clients: vec![ClientInfo {
                client: "hydor".into(),
                instance: String::new(),
                version: "0.124.0".into(),
                since: 10_000_000_000 - 180_000,
            }],
            worker_mb: Some(140),
            llama_pid: Some(77),
            log: "/l".into(),
        };
        let t = status_text(&st, &info, Some((300, 900)), 10_000_000_000);
        for want in [
            "Grayling 0.1.0 is ready",
            "Set up:          yes",
            "a personal model, learnt 1 day ago, from 2.5M words",
            "Language model:  off (Turned off in the settings)",
            "engine host 140 MB, language model server 1.2 GB (300 MB in memory of its own, 900 MB files mapped; pid 77)",
            "hydor 0.124.0 (since 3 minutes ago)",
            "idle, last 1 hour ago",
            "12 answered, median 30 ms, 90% within 48 ms",
            "2 words",
        ] {
            assert!(t.contains(want), "{want:?} is not in\n{t}");
        }
    }
}
