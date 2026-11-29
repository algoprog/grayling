//! The host's side of running other programs: the fetch child (a plan in, progress out) and plain commands (uv). No network code here:
//! only processes, pipes and a way to stop them.

use crate::plan::{Plan, Progress};
use crate::setup::{Cancel, SetupError};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// How the `grayling fetch` child is started: a program and the arguments before the plan (the `grayling` program itself, `fetch`).
#[derive(Clone, Debug)]
pub struct FetchCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

impl FetchCommand {
    /// `<program> fetch`.
    pub fn new(program: impl Into<PathBuf>) -> FetchCommand {
        FetchCommand { program: program.into(), args: vec!["fetch".into()] }
    }
    /// This very program, run as `grayling fetch`: what the engine host uses.
    pub fn current() -> FetchCommand {
        FetchCommand::new(std::env::current_exe().unwrap_or_else(|_| PathBuf::from("grayling")))
    }
    /// Other arguments than `fetch`.
    pub fn with_args(mut self, args: impl IntoIterator<Item = impl Into<OsString>>) -> FetchCommand {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }
}

/// Ends the process when it goes out of scope.
struct Guard(Child);

impl Guard {
    fn kill(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            self.kill();
        }
    }
}

#[cfg(windows)]
fn quiet(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
fn quiet(_: &mut Command) {}

/// The last lines a program said (to put into an error).
#[derive(Clone, Default)]
struct Tail(Arc<Mutex<VecDeque<String>>>);

impl Tail {
    fn push(&self, line: &str) {
        let l = line.trim();
        if l.is_empty() {
            return;
        }
        let mut q = self.0.lock().unwrap();
        q.push_back(l.chars().take(300).collect());
        while q.len() > 8 {
            q.pop_front();
        }
    }
    fn last(&self, n: usize) -> String {
        let q = self.0.lock().unwrap();
        q.iter().skip(q.len().saturating_sub(n)).cloned().collect::<Vec<_>>().join(" ")
    }
}

fn drain(r: impl Read + Send + 'static, tail: Tail) {
    thread::spawn(move || {
        for l in BufReader::new(r).split(b'\n').map_while(Result::ok) {
            for part in String::from_utf8_lossy(&l).split('\r') {
                tail.push(part);
            }
        }
    });
}

/// Runs the fetch child with a plan: hears its progress through `on`, and ends it when `cancel` is set. Ok when it said `{"done": true}`.
pub fn run_child(cmd: &FetchCommand, plan: &Plan, cancel: &Cancel, on: &mut dyn FnMut(&Progress)) -> Result<(), SetupError> {
    if cancel.is_cancelled() {
        return Err(SetupError::Stopped);
    }
    let mut c = Command::new(&cmd.program);
    c.args(&cmd.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    quiet(&mut c);
    let mut guard = Guard(
        spawn(&mut c)
            .map_err(|e| SetupError::failed(format!("The download program ({}) could not be started: {e}", cmd.program.display())))?,
    );
    let mut stdin = guard.0.stdin.take().expect("piped");
    let stdout = guard.0.stdout.take().expect("piped");
    let tail = Tail::default();
    drain(guard.0.stderr.take().expect("piped"), tail.clone());
    let line = serde_json::to_string(plan).expect("a plan is plain data");
    // The plan, and the pipe stays open: closing it is how the child is told to stop.
    stdin
        .write_all(line.as_bytes())
        .and_then(|_| stdin.write_all(b"\n"))
        .and_then(|_| stdin.flush())
        .map_err(|e| SetupError::failed(format!("The download program did not take its plan: {e}")))?;
    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        for l in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
            if tx.send(String::from_utf8_lossy(&l).into_owned()).is_err() {
                break;
            }
        }
    });
    let (mut done, mut error) = (false, None::<String>);
    loop {
        if cancel.is_cancelled() {
            drop(stdin);
            guard.kill();
            return Err(SetupError::Stopped);
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(l) => match Progress::parse(l.trim()) {
                Ok(Progress::Done { done: d }) => done = d,
                Ok(Progress::Error { error: e }) => error = Some(e),
                Ok(p) => on(&p),
                Err(_) => {}
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(stdin);
    // It has said its last: give it a moment to end by itself.
    let until = Instant::now() + Duration::from_secs(5);
    let status = loop {
        match guard.0.try_wait() {
            Ok(Some(s)) => break Some(s),
            _ if Instant::now() > until => {
                guard.kill();
                break None;
            }
            _ => thread::sleep(Duration::from_millis(10)),
        }
    };
    if cancel.is_cancelled() {
        return Err(SetupError::Stopped);
    }
    if let Some(e) = error {
        return Err(if e == "Stopped" { SetupError::Stopped } else { SetupError::Failed(e) });
    }
    if done && status.is_none_or(|s| s.success()) {
        return Ok(());
    }
    thread::sleep(Duration::from_millis(30)); // let the last of its stderr arrive
    let code = status.map(|s| s.to_string()).unwrap_or_else(|| "it did not end".into());
    let more = tail.last(3);
    Err(SetupError::failed(format!(
        "The download program ended without finishing ({code}){}",
        if more.is_empty() { String::new() } else { format!(": {more}") }
    )))
}

/// Starts a command. A program that was written a moment ago may be "busy" (Linux: ETXTBSY) while another thread's fork still holds the
/// descriptor it was written through; that passes in a few milliseconds, so it is tried again (a few times) rather than failed.
fn spawn(c: &mut Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match c.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 25 => {
                tries += 1;
                thread::sleep(Duration::from_millis(20));
            }
            r => return r,
        }
    }
}

/// Runs a command to its end (uv): `label` is what it is doing, for the error that says it failed. Stops it when `cancel` is set.
pub fn run_command(
    program: &Path,
    args: &[OsString],
    env: &[(String, String)],
    env_remove: &[&str],
    label: &str,
    cancel: &Cancel,
) -> Result<(), SetupError> {
    if cancel.is_cancelled() {
        return Err(SetupError::Stopped);
    }
    let mut c = Command::new(program);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for k in env_remove {
        c.env_remove(k);
    }
    c.envs(env.iter().map(|(k, v)| (k, v)));
    quiet(&mut c);
    let mut guard =
        Guard(spawn(&mut c).map_err(|e| SetupError::failed(format!("{label} failed: {} could not be started ({e})", program.display())))?);
    let tail = Tail::default();
    drain(guard.0.stdout.take().expect("piped"), tail.clone());
    drain(guard.0.stderr.take().expect("piped"), tail.clone());
    loop {
        if cancel.is_cancelled() {
            guard.kill();
            return Err(SetupError::Stopped);
        }
        match guard.0.try_wait() {
            Ok(Some(s)) => {
                if s.success() {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(30));
                let more = tail.last(3);
                return Err(SetupError::failed(format!(
                    "{label} failed{}",
                    if more.is_empty() { String::new() } else { format!(": {more}") }
                )));
            }
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(SetupError::failed(format!("{label} failed: {e}"))),
        }
    }
}

/// ETXTBSY ("text file busy"): a program is started while it is still being written (Unix; 26 on Linux and macOS).
fn is_text_busy(e: &std::io::Error) -> bool {
    #[cfg(unix)]
    {
        e.raw_os_error() == Some(26)
    }
    #[cfg(not(unix))]
    {
        let _ = e;
        false
    }
}

/// Whether a program ends with success within `timeout` (it is killed after that).
pub fn runs_ok(program: &Path, args: &[&str], timeout: Duration) -> bool {
    let mut c = Command::new(program);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    quiet(&mut c);
    // A program written a moment ago can still be open for writing in a child that another thread is forking (its exec has not run
    // yet): the system then says "text file busy". That is over in a few milliseconds, so it is tried again for a while.
    let mut tries = 0;
    let child = loop {
        match c.spawn() {
            Ok(child) => break child,
            Err(e) if is_text_busy(&e) && tries < 200 => {
                tries += 1;
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => return false,
        }
    };
    let mut guard = Guard(child);
    let until = Instant::now() + timeout;
    loop {
        match guard.0.try_wait() {
            Ok(Some(s)) => return s.success(),
            Ok(None) if Instant::now() < until => thread::sleep(Duration::from_millis(10)),
            _ => {
                guard.kill();
                return false;
            }
        }
    }
}
