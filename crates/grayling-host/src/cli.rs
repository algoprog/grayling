//! The command line: `grayling serve`, `status`, `stop`, `info`, `suggest`, `version`. (`try`, `http`, `setup`, `learn` and `fetch`
//! are added to the match in `run` by the parts that bring them.)

use std::process::ExitCode;
use std::time::{Duration, Instant};

use grayling_protocol::client::{Client, ClientError, Options};
use grayling_protocol::messages::*;
use grayling_protocol::paths::Paths;

use crate::host::{Host, HostOptions, StartError};
use crate::seams::Parts;
use crate::service::{End, Timings};
use crate::version;

const USAGE: &str = "grayling: word suggestions as you type, on this computer

  grayling serve [--idle-exit SECONDS] [--or-fail]   run the engine host (clients start it themselves)
  grayling status [--json]                           what the engine host is doing
  grayling info                                      the host's process, folders and clients
  grayling stop                                      end the engine host
  grayling suggest TEXT [--after TEXT] [--json]      the rest of the word at the end of TEXT
  grayling version";

pub fn main() -> ExitCode {
    run(std::env::args().skip(1).collect())
}

pub fn run(args: Vec<String>) -> ExitCode {
    let rest = args.get(1..).unwrap_or(&[]);
    match args.first().map(String::as_str) {
        Some("serve") => serve(rest),
        Some("status") => status(rest),
        Some("info") => info(),
        Some("stop") => stop(),
        Some("suggest") => suggest(rest),
        Some("version" | "--version" | "-V") => {
            println!("grayling {} (protocol {})", version(), PROTOCOL);
            ExitCode::SUCCESS
        }
        // The commands of the parts that come next (`try`, `http`, `setup`, `learn`, `fetch`) go here.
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

// ---- serve --------------------------------------------------------------------------------------------------------------

fn serve(args: &[String]) -> ExitCode {
    let mut idle: Option<f64> = None;
    let mut or_fail = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--or-fail" => or_fail = true,
            "--idle-exit" => match it.next().and_then(|v| v.parse::<f64>().ok()).filter(|v| *v >= 0.0 && v.is_finite()) {
                Some(s) => idle = Some(s),
                None => {
                    eprintln!("grayling serve: --idle-exit needs a number of seconds");
                    return ExitCode::from(2);
                }
            },
            other => {
                eprintln!("grayling serve: not an option: {other}");
                return ExitCode::from(2);
            }
        }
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
    private_files();
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("grayling serve: {e}");
            return ExitCode::from(1);
        }
    };
    rt.block_on(async move {
        let opts = HostOptions { paths, version: version(), off, timings, parts: Parts::standard() };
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

/// Files made by this program and its children are private to the person.
#[allow(unsafe_code)]
fn private_files() {
    #[cfg(unix)]
    // SAFETY: umask only sets this process's file creation mask.
    unsafe {
        libc::umask(0o077);
    }
}

// ---- the clients --------------------------------------------------------------------------------------------------------

fn options() -> Options {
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

fn status(args: &[String]) -> ExitCode {
    let json = args.iter().any(|a| a == "--json");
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
    let s = &st.status;
    let state = serde_json::to_value(s.state).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    println!("state:     {state}{}", s.detail.as_ref().map(|d| format!(" ({d})")).unwrap_or_default());
    let llm = serde_json::to_value(s.llm.state).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    println!("language model: {llm}{}", s.llm.detail.as_ref().map(|d| format!(" ({d})")).unwrap_or_default());
    println!("small model: {}", s.model.kind);
    println!("learning:  {}", serde_json::to_value(s.training.state).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default());
    if let Some(t) = &s.stats {
        println!("requests:  {}{}", t.requests, t.p50_ms.map(|p| format!(", median {p} ms")).unwrap_or_default());
    }
    println!("engine:    {}", s.engine);
    ExitCode::SUCCESS
}

fn info() -> ExitCode {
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

fn stop() -> ExitCode {
    let c = match Client::connect(&options(), |_| {}) {
        Ok(c) => c,
        Err(_) => {
            println!("The engine host is not running.");
            return ExitCode::SUCCESS;
        }
    };
    let (tx, rx) = std::sync::mpsc::channel();
    c.on_close(move || {
        let _ = tx.send(());
    });
    if let Err(e) = c.stop() {
        return fail(e);
    }
    // It ends within a few seconds: the connection closing is the sign.
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(()) => println!("Stopped."),
        Err(_) => println!("Asked to stop; it has not ended yet."),
    }
    ExitCode::SUCCESS
}

fn suggest(args: &[String]) -> ExitCode {
    let mut text: Option<String> = None;
    let mut after: Option<String> = None;
    let mut json = false;
    let mut wait = 60.0;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => json = true,
            "--after" => after = it.next().cloned(),
            "--wait" => wait = it.next().and_then(|v| v.parse().ok()).unwrap_or(wait),
            other if text.is_none() && !other.starts_with("--") => text = Some(other.to_string()),
            other => {
                eprintln!("grayling suggest: not understood: {other}\n\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let Some(text) = text else {
        eprintln!("grayling suggest: give the text before the caret\n\n{USAGE}");
        return ExitCode::from(2);
    };
    let c = match Client::connect_or_start(&options(), |_| {}) {
        Ok(c) => c,
        Err(e) => return fail(e),
    };
    let req = SuggestRequest { text, after, fix: true, precision: Some(0.2), tab: Some("cli".into()), ..Default::default() };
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
                    println!("{}", serde_json::json!({ "none": why }));
                } else {
                    eprintln!("no suggestion: {why}{}", if why == "starting" { " (still starting; try again)" } else { "" });
                }
                return ExitCode::from(1);
            }
            Err(e) => return fail(e),
        }
    }
}
