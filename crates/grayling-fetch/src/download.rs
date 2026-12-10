//! The child's side: one file from the web to its place.
//!
//! `ureq` with rustls and the system's trust store (the platform verifier), the usual proxy variables (`HTTPS_PROXY`, `ALL_PROXY`,
//! `NO_PROXY`…), and one header about the client: `User-Agent: grayling`. Redirects are followed here, hop by hop, so that each address
//! is checked: `https` only (`http://127.0.0.1` and other loopback addresses too, for tests).
//!
//! A download goes to `<dest>.part` and takes its name only when its size and SHA-256 are right. A part that is there is
//! resumed with a `Range` request (a server that sends the whole file again starts it over). No data for the stall time is an error.
//!
//! A transfer that fails for a reason that passes (a connection cut off or reset, no connection, a DNS failure, a stall, a body cut short,
//! an HTTP 408, 429 or 5xx) is tried again by `download_file` itself, a few times with waits between (see [`Options::retry_waits`]), each
//! time from where the part ends. Anything else (a 404 or 403, a wrong size or checksum, a disk error, a stop) is not.

use crate::plan::PlanFile;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use ureq::config::AutoHeaderValue;
use ureq::http::Uri;
use ureq::tls::{RootCerts, TlsConfig};

/// The only thing the client says about itself.
pub const USER_AGENT: &str = "grayling";
const MAX_REDIRECTS: usize = 10;
const CHUNK: usize = 64 * 1024;
/// Free disk kept beyond what a download needs (as Hydor's `+ 0.2` GB).
pub const DISK_MARGIN: u64 = 200 * 1024 * 1024;

/// Why a download did not happen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FetchError {
    /// Cancelled (the parent went away or said stop).
    Stopped,
    /// A sentence for the person.
    Failed(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Stopped => f.write_str("Stopped"),
            FetchError::Failed(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for FetchError {}

pub(crate) fn failed<T>(s: impl Into<String>) -> Result<T, FetchError> {
    Err(FetchError::Failed(s.into()))
}

/// The waits before the tries after the first one: five more tries.
pub const RETRY_WAITS_SECS: [u64; 5] = [2, 5, 15, 30, 60];
/// An attempt that brought this many bytes more starts the count of tries over (a long download on a poor line goes on while it moves).
const PROGRESS_RESETS: u64 = 1 << 20;
/// But never more attempts than this in all.
const MAX_TRIES: u32 = 40;

/// How a download goes.
#[derive(Clone)]
pub struct Options {
    /// No data for this long is an error.
    pub stall: Duration,
    /// Set to stop (the part is kept).
    pub cancel: Arc<AtomicBool>,
    /// A transfer that failed for a reason that passes is tried again after each of these waits in turn (none: no tries again).
    pub retry_waits: Vec<Duration>,
}

impl Options {
    pub fn new(stall: Duration, cancel: Arc<AtomicBool>) -> Options {
        Options { stall, cancel, retry_waits: RETRY_WAITS_SECS.iter().map(|s| Duration::from_secs(*s)).collect() }
    }
    /// The waits between tries (none: the first failure is the answer).
    pub fn with_retry_waits(mut self, waits: Vec<Duration>) -> Options {
        self.retry_waits = waits;
        self
    }
    pub(crate) fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// What a download tells as it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Bytes of the file that are there (`total` 0: not known).
    Bytes { done: u64, total: u64 },
    /// All of them are there; the SHA-256 is being checked.
    Check { total: u64 },
}

/// `<dest>.part`.
pub fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

/// The lower-case hex SHA-256 of a file.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    sha256_file_with(path, &|| false).map(|s| s.expect("not stopped"))
}

fn sha256_file_with(path: &Path, stop: &dyn Fn() -> bool) -> std::io::Result<Option<String>> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if stop() {
            return Ok(None);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(Some(hex(&h.finalize())))
}

pub fn hex(bytes: &[u8]) -> String {
    use fmt::Write as _;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Free space where `dir` is (or would be), in bytes; `u64::MAX` when it cannot be told.
pub fn free_bytes(dir: &Path) -> u64 {
    let mut d = dir;
    loop {
        if let Ok(n) = fs4::available_space(d) {
            return n;
        }
        match d.parent() {
            Some(p) if !p.as_os_str().is_empty() => d = p,
            _ => return u64::MAX,
        }
    }
}

pub(crate) fn is_loopback(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    h.eq_ignore_ascii_case("localhost") || h.parse::<std::net::IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false)
}

/// Whether an address may be downloaded from: `https`, or `http` to this computer (for tests).
pub fn check_url(url: &str) -> Result<Uri, String> {
    let uri: Uri = url.parse().map_err(|_| "Only https addresses are downloaded from (this one is not a web address)".to_string())?;
    let host = uri.host().unwrap_or("");
    match uri.scheme_str() {
        Some("https") if !host.is_empty() => Ok(uri),
        Some("http") if is_loopback(host) => Ok(uri),
        _ => Err(format!("Only https addresses are downloaded from ({})", if host.is_empty() { "no host" } else { host })),
    }
}

/// A `Location` against the address it came with.
fn resolve(base: &str, loc: &str) -> Result<String, String> {
    if loc.starts_with("http://") || loc.starts_with("https://") {
        return Ok(loc.to_string());
    }
    let b: Uri = base.parse().map_err(|_| "bad redirect".to_string())?;
    let scheme = b.scheme_str().unwrap_or("https");
    let auth = b.authority().map(|a| a.as_str()).unwrap_or("");
    if let Some(rest) = loc.strip_prefix("//") {
        return Ok(format!("{scheme}://{rest}"));
    }
    if loc.starts_with('/') {
        return Ok(format!("{scheme}://{auth}{loc}"));
    }
    let path = b.path();
    let dir = &path[..path.rfind('/').map(|i| i + 1).unwrap_or(0)];
    Ok(format!("{scheme}://{auth}{dir}{loc}"))
}

fn agent_for(uri: &Uri, stall: Duration) -> ureq::Agent {
    let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
    let mut b = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(false)
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent(USER_AGENT)
        .accept(AutoHeaderValue::None)
        .accept_encoding(AutoHeaderValue::None)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some((stall * 2).max(Duration::from_secs(10))));
    // The proxy variables decide (ureq reads them, and NO_PROXY); this computer's own addresses never go through a proxy.
    if is_loopback(uri.host().unwrap_or("")) {
        b = b.proxy(None);
    }
    b.build().into()
}

enum Msg {
    /// The body begins at byte `start` of the file; `end` is where it ends when the server said (Content-Length).
    Head {
        start: u64,
        end: Option<u64>,
    },
    /// 416: `total` is the file's size when the server said.
    RangeRefused {
        total: Option<u64>,
    },
    Chunk(Vec<u8>),
    End,
    Err(Bad),
}

/// What went wrong with a request, and whether it may pass.
struct Bad {
    text: String,
    transient: bool,
}

impl Bad {
    fn passing(text: impl Into<String>) -> Bad {
        Bad { text: text.into(), transient: true }
    }
}

impl From<String> for Bad {
    fn from(text: String) -> Bad {
        Bad { text, transient: false }
    }
}

impl From<&str> for Bad {
    fn from(text: &str) -> Bad {
        Bad { text: text.into(), transient: false }
    }
}

/// A failed request: the network's trouble passes, a refusal or a bad address does not.
fn call_error(e: ureq::Error) -> Bad {
    let transient = matches!(&e, ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed);
    Bad { text: e.to_string(), transient }
}

/// Whether an HTTP status may pass: asked to wait (408, 429) or the server's own trouble (5xx).
fn status_passes(s: u16) -> bool {
    matches!(s, 408 | 429) || (500..600).contains(&s)
}

/// `bytes 100-999/1000` → (100, Some(1000)); `bytes */1000` → (None, Some(1000)).
fn parse_content_range(v: &str) -> (Option<u64>, Option<u64>) {
    let Some(rest) = v.trim().strip_prefix("bytes ") else { return (None, None) };
    let (range, total) = rest.split_once('/').unwrap_or((rest, "*"));
    let start = range.split('-').next().and_then(|s| s.trim().parse().ok());
    (start, total.trim().parse().ok())
}

/// The request, on a thread of its own (a read that hangs cannot be stopped from outside: the caller walks away from it).
fn request(url: String, have: u64, stall: Duration, tx: mpsc::SyncSender<Msg>, abort: Arc<AtomicBool>) {
    let r = (|| -> Result<(), Bad> {
        let mut url = url;
        // `http` to this computer is for tests: only an address that began so may go on so (an https server cannot send the client to a
        // service on this computer).
        let local_http = check_url(&url)?.scheme_str() == Some("http");
        for _ in 0..=MAX_REDIRECTS {
            let uri = check_url(&url)?;
            if uri.scheme_str() == Some("http") && !local_http {
                return Err("The server redirected to an address that is not https".into());
            }
            let agent = agent_for(&uri, stall);
            let mut req = agent.get(&url);
            if have > 0 {
                req = req.header("Range", format!("bytes={have}-"));
            }
            let resp = req.call().map_err(call_error)?;
            let status = resp.status();
            let header = |n: &str| resp.headers().get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
            match status.as_u16() {
                301 | 302 | 303 | 307 | 308 => {
                    let loc = header("location").ok_or(Bad::from("The server redirected without saying where"))?;
                    url = resolve(&url, &loc)?;
                    continue;
                }
                416 => {
                    let total = header("content-range").and_then(|v| parse_content_range(&v).1);
                    let _ = tx.send(Msg::RangeRefused { total });
                    return Ok(());
                }
                s @ (200 | 206) => {
                    let len = header("content-length").and_then(|v| v.trim().parse::<u64>().ok());
                    let (start, end) = if s == 206 {
                        let (start, total) = header("content-range").map(|v| parse_content_range(&v)).unwrap_or((None, None));
                        let start = start.unwrap_or(have);
                        (start, len.map(|l| start + l).or(total))
                    } else {
                        (0, len)
                    };
                    if tx.send(Msg::Head { start, end }).is_err() {
                        return Ok(());
                    }
                    let mut reader = resp.into_body().into_reader();
                    let mut buf = vec![0u8; CHUNK];
                    loop {
                        if abort.load(Ordering::Relaxed) {
                            return Ok(());
                        }
                        match reader.read(&mut buf) {
                            Ok(0) => {
                                let _ = tx.send(Msg::End);
                                return Ok(());
                            }
                            Ok(n) => {
                                if tx.send(Msg::Chunk(buf[..n].to_vec())).is_err() {
                                    return Ok(());
                                }
                            }
                            Err(e) => return Err(Bad::passing(format!("The connection was cut off: {e}"))),
                        }
                    }
                }
                s => {
                    let why = status.canonical_reason().unwrap_or("");
                    return Err(Bad { text: format!("The server answered {s} {why}").trim().to_string(), transient: status_passes(s) });
                }
            }
        }
        Err("Too many redirects".into())
    })();
    if let Err(e) = r {
        let _ = tx.send(Msg::Err(e));
    }
}

enum Transfer {
    Done,
    /// The server has nothing past what is there: the file may be whole.
    Refused(Option<u64>),
    /// The server's bytes do not go on from what is there.
    StartOver,
}

fn plural(n: u64) -> String {
    format!("{n} second{}", if n == 1 { "" } else { "s" })
}

/// Why a transfer ended without the bytes.
enum Failure {
    /// For good (or stopped): it is the answer.
    Final(FetchError),
    /// For a reason that passes: it may be tried again (the sentence is for the person).
    Passing(String),
}

impl From<FetchError> for Failure {
    fn from(e: FetchError) -> Failure {
        Failure::Final(e)
    }
}

fn transfer(f: &PlanFile, part: &Path, have: u64, o: &Options, on: &mut dyn FnMut(Event)) -> Result<Transfer, Failure> {
    let name = name_of(part);
    let (tx, rx) = mpsc::sync_channel::<Msg>(8);
    let abort = Arc::new(AtomicBool::new(false));
    {
        let (url, abort, stall) = (f.url.clone(), abort.clone(), o.stall);
        std::thread::spawn(move || request(url, have, stall, tx, abort));
    }
    let giveup = |abort: &Arc<AtomicBool>| abort.store(true, Ordering::Relaxed);
    let mut last = Instant::now();
    let mut out: Option<File> = None;
    let (mut done, mut total, mut end) = (have, f.bytes.unwrap_or(0), None::<u64>);
    let tick = Duration::from_millis(100).min(o.stall / 2).max(Duration::from_millis(5));
    loop {
        if o.stopped() {
            giveup(&abort);
            return Err(FetchError::Stopped.into());
        }
        match rx.recv_timeout(tick) {
            Ok(Msg::Head { start, end: e }) => {
                last = Instant::now();
                if start > have {
                    giveup(&abort);
                    return Ok(Transfer::StartOver);
                }
                let mut file = OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(part)
                    .map_err(|e| FetchError::Failed(format!("{name}: {e}")))?;
                file.set_len(start)
                    .and_then(|_| file.seek(SeekFrom::Start(start)).map(|_| ()))
                    .map_err(|e| FetchError::Failed(format!("{name}: {e}")))?;
                out = Some(file);
                done = start;
                end = e;
                if f.bytes.is_none() {
                    total = e.unwrap_or(0);
                }
                on(Event::Bytes { done, total });
            }
            Ok(Msg::RangeRefused { total }) => {
                giveup(&abort);
                return Ok(Transfer::Refused(total));
            }
            Ok(Msg::Chunk(b)) => {
                last = Instant::now();
                let Some(file) = out.as_mut() else { return Err(FetchError::Failed("The download answered out of order".into()).into()) };
                file.write_all(&b).map_err(|e| FetchError::Failed(format!("{name}: {e}")))?;
                done += b.len() as u64;
                if f.bytes.is_some_and(|n| done > n) {
                    giveup(&abort);
                    drop(out);
                    let _ = fs::remove_file(part);
                    return Err(FetchError::Failed(format!("{name} is bigger than it should be; try again")).into());
                }
                on(Event::Bytes { done, total });
            }
            Ok(Msg::End) => {
                if let Some(file) = out.as_mut() {
                    file.flush().map_err(|e| FetchError::Failed(format!("{name}: {e}")))?;
                }
                if let Some(e) = end.filter(|e| done < *e) {
                    return Err(Failure::Passing(format!("The download was cut off ({done} of {e} bytes of {name})")));
                }
                return Ok(Transfer::Done);
            }
            Ok(Msg::Err(Bad { text, transient })) => {
                let why = format!("The download of {name} failed: {text}");
                return Err(if transient { Failure::Passing(why) } else { Failure::Final(FetchError::Failed(why)) });
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if last.elapsed() >= o.stall {
                    giveup(&abort);
                    return Err(Failure::Passing(format!("The download stopped: no data came for {}", plural(o.stall.as_secs().max(1)))));
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Failure::Passing("The download ended unexpectedly".into())),
        }
    }
}

/// Waits `d`, or less when stopped (`Stopped` then).
fn wait(d: Duration, o: &Options) -> Result<(), FetchError> {
    let end = Instant::now() + d;
    loop {
        if o.stopped() {
            return Err(FetchError::Stopped);
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
}

/// An error that says how many tries were made, when it was more than one.
fn after(e: FetchError, tries: u32) -> FetchError {
    match e {
        FetchError::Failed(s) if tries > 1 => FetchError::Failed(format!("{s} (after {tries} tries)")),
        e => e,
    }
}

/// Downloads `f` to `dest` (what is there already is kept when it is the right size). Resumes `<dest>.part`, checks size and SHA-256,
/// renames into place. A transfer that fails for a reason that passes is tried again after each of `o.retry_waits`, from where the part
/// ends; the progress told never goes back.
pub fn download_file(f: &PlanFile, dest: &Path, o: &Options, on: &mut dyn FnMut(Event)) -> Result<(), FetchError> {
    let name = name_of(dest);
    check_url(&f.url).map_err(FetchError::Failed)?;
    if let Ok(m) = fs::metadata(dest) {
        if m.is_file() && f.bytes.is_none_or(|b| b == m.len()) {
            on(Event::Bytes { done: m.len(), total: m.len() });
            return Ok(());
        }
        let _ = fs::remove_file(dest);
    }
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).map_err(|e| FetchError::Failed(format!("Could not make the folder {}: {e}", dir.display())))?;
    }
    let part = part_path(dest);
    let mut restarted = false;
    // Tries made, and tries since the last one that moved (what the next wait is picked by).
    let (mut tries, mut streak) = (1u32, 0usize);
    let mut high = 0u64;
    let mut told = |e: Event| match e {
        Event::Bytes { done, total } => {
            high = high.max(done);
            on(Event::Bytes { done: high, total });
        }
        e => on(e),
    };
    loop {
        let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if f.bytes.is_some_and(|b| have > b) {
            let _ = fs::remove_file(&part);
            have = 0;
        }
        if f.bytes.is_none_or(|b| have < b) {
            match transfer(f, &part, have, o, &mut told) {
                Ok(Transfer::Done) => {}
                Ok(Transfer::Refused(total)) => {
                    // The part is whole already (the server has no more of it), or it is not what the server has: start it over.
                    if have > 0 && total == Some(have) {
                        // whole: the checks below say so
                    } else if !restarted {
                        let _ = fs::remove_file(&part);
                        restarted = true;
                        continue;
                    } else {
                        return Err(after(FetchError::Failed(format!("The server would not send {name}; try again")), tries));
                    }
                }
                Ok(Transfer::StartOver) => {
                    if restarted {
                        return Err(after(FetchError::Failed(format!("The server sent {name} from the wrong place; try again")), tries));
                    }
                    let _ = fs::remove_file(&part);
                    restarted = true;
                    continue;
                }
                Err(Failure::Final(e)) => return Err(after(e, tries)),
                Err(Failure::Passing(why)) => {
                    let now = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                    if now >= have.saturating_add(PROGRESS_RESETS) {
                        streak = 0;
                    }
                    let Some(pause) = o.retry_waits.get(streak).filter(|_| tries < MAX_TRIES) else {
                        return Err(after(FetchError::Failed(why), tries));
                    };
                    wait(*pause, o)?;
                    streak += 1;
                    tries += 1;
                    continue;
                }
            }
        }
        let size = fs::metadata(&part).map(|m| m.len()).map_err(|e| FetchError::Failed(format!("{name}: {e}")))?;
        if let Some(b) = f.bytes.filter(|b| *b != size) {
            let _ = fs::remove_file(&part);
            return Err(after(FetchError::Failed(format!("{name} did not arrive whole ({size} of {b} bytes); try again")), tries));
        }
        if let Some(want) = &f.sha256 {
            told(Event::Check { total: size });
            let got = sha256_file_with(&part, &|| o.stopped()).map_err(|e| FetchError::Failed(format!("{name}: {e}")))?;
            let Some(got) = got else { return Err(FetchError::Stopped) };
            if !got.eq_ignore_ascii_case(want) {
                let _ = fs::remove_file(&part);
                return Err(after(FetchError::Failed(format!("{name} arrived damaged (its checksum is wrong); try again")), tries));
            }
        }
        fs::rename(&part, dest).map_err(|e| FetchError::Failed(format!("Could not put {name} in its place: {e}")))?;
        return Ok(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_and_this_computer() {
        assert!(check_url("https://huggingface.co/a/b").is_ok());
        assert!(check_url("http://127.0.0.1:8080/x").is_ok());
        assert!(check_url("http://localhost/x").is_ok());
        assert!(check_url("http://[::1]:1/x").is_ok());
        assert!(check_url("http://example.com/x").is_err());
        assert!(check_url("ftp://example.com/x").is_err());
        assert!(check_url("file:///etc/passwd").is_err());
        assert!(check_url("not a url").is_err());
    }

    #[test]
    fn locations_are_resolved() {
        let b = "https://github.com/a/b/c.tar.gz";
        assert_eq!(resolve(b, "https://x.org/y").unwrap(), "https://x.org/y");
        assert_eq!(resolve(b, "/z/w").unwrap(), "https://github.com/z/w");
        assert_eq!(resolve(b, "d.bin").unwrap(), "https://github.com/a/b/d.bin");
        assert_eq!(resolve(b, "//cdn.org/q").unwrap(), "https://cdn.org/q");
    }

    #[test]
    fn content_ranges() {
        assert_eq!(parse_content_range("bytes 100-999/1000"), (Some(100), Some(1000)));
        assert_eq!(parse_content_range("bytes */1000"), (None, Some(1000)));
        assert_eq!(parse_content_range("bytes 5-9/*"), (Some(5), None));
        assert_eq!(parse_content_range("nonsense"), (None, None));
    }

    #[test]
    fn sums() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        fs::write(&p, b"abc").unwrap();
        assert_eq!(sha256_file(&p).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
