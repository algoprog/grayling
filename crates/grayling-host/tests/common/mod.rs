//! Helpers of the tests: a temporary GRAYLING_HOME (never the real one), a raw socket, the `grayling` program, processes.
#![allow(dead_code, unused_imports)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use grayling_host::service::Timings;
use grayling_host::testing::{Fakes, TestHost};
use grayling_protocol::client::{Client, Options};
use grayling_protocol::messages::*;
use grayling_protocol::paths::Paths;
use serde_json::{Value, json};

pub const BIN: &str = env!("CARGO_BIN_EXE_grayling");

pub fn home() -> tempfile::TempDir {
    tempfile::Builder::new().prefix("grayling-test-").tempdir().unwrap()
}

/// Timings that do not end the host by themselves.
pub fn quiet() -> Timings {
    Timings { idle_exit: Duration::from_secs(3600), ..Timings::default() }
}

pub fn start(home: &Path, fakes: &Fakes, timings: Timings) -> TestHost {
    TestHost::start(home, "0.1.0", timings, fakes.parts()).unwrap()
}

pub fn opts(paths: &Paths, client: &str) -> Options {
    let mut o = Options::new(client, "1.0.0");
    o.paths = Some(paths.clone());
    o.engine = "0.1.0".into();
    o.request_timeout = Duration::from_secs(10);
    o
}

/// A client connected to the host that is running (never starts one).
pub fn client(paths: &Paths, name: &str) -> Client {
    Client::connect(&opts(paths, name), |_| {}).unwrap()
}

pub fn client_events(paths: &Paths, name: &str) -> (Client, std::sync::mpsc::Receiver<Event>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let c = Client::connect(&opts(paths, name), move |e| drop(tx.send(e))).unwrap();
    (c, rx)
}

pub fn until<T>(within: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let end = Instant::now() + within;
    loop {
        if let Some(v) = f() {
            return Some(v);
        }
        if Instant::now() >= end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Warms the host until the engine is loaded.
pub fn wait_loaded(c: &Client, host: &TestHost) {
    c.warm().unwrap();
    assert!(until(Duration::from_secs(10), || host.service.is_loaded().then_some(())).is_some(), "the engine did not load");
}

pub fn req(text: &str) -> SuggestRequest {
    SuggestRequest { text: text.into(), ..Default::default() }
}

pub fn req_tab(text: &str, tab: &str) -> SuggestRequest {
    SuggestRequest { text: text.into(), tab: Some(tab.into()), ..Default::default() }
}

// ---- a raw connection ---------------------------------------------------------------------------------------------------------

#[cfg(unix)]
pub struct Raw {
    pub w: std::os::unix::net::UnixStream,
    pub r: BufReader<std::os::unix::net::UnixStream>,
}

#[cfg(unix)]
impl Raw {
    pub fn connect(paths: &Paths) -> Raw {
        let grayling_protocol::paths::Socket::Unix(p) = &paths.socket else { panic!("not Unix") };
        let s = std::os::unix::net::UnixStream::connect(p).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Raw { r: BufReader::new(s.try_clone().unwrap()), w: s }
    }

    pub fn send(&mut self, line: &str) {
        self.w.write_all(line.as_bytes()).unwrap();
        self.w.write_all(b"\n").unwrap();
    }

    pub fn send_json(&mut self, v: Value) {
        self.send(&v.to_string());
    }

    /// The next line as JSON; None at the end of the stream.
    pub fn recv(&mut self) -> Option<Value> {
        let mut l = String::new();
        match self.r.read_line(&mut l) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(serde_json::from_str(&l).unwrap_or_else(|_| panic!("not JSON: {l:?}"))),
        }
    }

    pub fn hello(&mut self, client: &str) -> Value {
        self.send_json(json!({"id": 1, "op": "hello", "protocol": 1, "client": client, "instance": "", "version": "1", "engine": "0.1.0"}));
        self.recv().expect("an answer to hello")
    }

    /// Whether the host closes the connection (within `within`).
    pub fn closed(&mut self, within: Duration) -> bool {
        let end = Instant::now() + within;
        // A socket the host has closed refuses a timeout on macOS (InvalidInput): that is closed too.
        if self.r.get_ref().set_read_timeout(Some(Duration::from_millis(100))).is_err() {
            return true;
        }
        loop {
            let mut l = String::new();
            match self.r.read_line(&mut l) {
                Ok(0) => return true,
                Ok(_) => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => return true,
            }
            if Instant::now() >= end {
                return false;
            }
        }
    }
}

// ---- processes ---------------------------------------------------------------------------------------------------------------

pub fn spawn_serve(home: &Path, args: &[&str], extra_env: &[(&str, &str)]) -> std::process::Child {
    let mut c = std::process::Command::new(BIN);
    c.arg("serve")
        .args(args)
        .env("GRAYLING_HOME", home)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    for (k, v) in extra_env {
        c.env(k, v);
    }
    c.spawn().unwrap()
}

pub fn wait_exit(c: &mut std::process::Child, within: Duration) -> Option<std::process::ExitStatus> {
    until(within, || c.try_wait().unwrap())
}

#[cfg(unix)]
pub fn pid_alive(pid: u32) -> bool {
    grayling_host::procs::alive(pid)
}

/// The `grayling serve` processes that run with this GRAYLING_HOME (Linux: read from /proc).
#[cfg(target_os = "linux")]
pub fn hosts_of(home: &Path) -> Vec<u32> {
    hosts_with_env(&format!("GRAYLING_HOME={}", home.display()))
}

/// The `grayling serve` processes that have this entry (`NAME=value`) in their environment (Linux: read from /proc).
#[cfg(target_os = "linux")]
pub fn hosts_with_env(want: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(cmd) = std::fs::read(format!("/proc/{pid}/cmdline")) else { continue };
        let cmd = String::from_utf8_lossy(&cmd).replace('\0', " ");
        if !cmd.contains("grayling") || !cmd.contains(" serve") {
            continue;
        }
        let Ok(env) = std::fs::read(format!("/proc/{pid}/environ")) else { continue };
        if env.split(|b| *b == 0).any(|v| v == want.as_bytes()) && grayling_host::procs::alive(pid) {
            // A zombie is not a host.
            if std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.rsplit(") ").next().is_some_and(|r| r.starts_with('Z')))
            {
                continue;
            }
            out.push(pid);
        }
    }
    out
}

/// The same where /proc is not there (macOS: `ps eww` shows the environment after the command line). Not run on a Mac yet.
#[cfg(all(unix, not(target_os = "linux")))]
pub fn hosts_of(home: &Path) -> Vec<u32> {
    let want = format!("GRAYLING_HOME={}", home.display());
    let Ok(out) = std::process::Command::new("ps").args(["eww", "-axo", "pid=,command="]).output() else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains(&want) && l.contains("grayling") && l.contains(" serve"))
        .filter_map(|l| l.split_whitespace().next()?.parse::<u32>().ok())
        .filter(|p| grayling_host::procs::alive(*p))
        .collect()
}

/// Ends any host of this home (a test that failed must not leave one).
pub fn cleanup(paths: &Paths) {
    if let Ok(c) = Client::connect(&opts(paths, "cleanup"), |_| {}) {
        let _ = c.stop();
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Ends the hosts of this home when it is dropped, however the test went (a failed assertion must not leave one running).
pub struct Cleanup(pub Paths);
impl Drop for Cleanup {
    fn drop(&mut self) {
        cleanup(&self.0);
    }
}

pub fn path_str(p: &Path) -> String {
    p.display().to_string()
}

pub fn binary() -> PathBuf {
    PathBuf::from(BIN)
}
