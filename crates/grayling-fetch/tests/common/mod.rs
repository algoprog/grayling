//! A web server for the tests: std only, on 127.0.0.1, with the behaviours a download meets.
#![allow(dead_code)]

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Clone)]
pub enum Route {
    /// The file, with `Range` understood (206, 416).
    File(Vec<u8>),
    /// The file, with `Range` ignored: 200 with all of it.
    NoRange(Vec<u8>),
    /// The file, a chunk at a time, `ms` apart (with `Range` understood).
    Slow {
        body: Vec<u8>,
        chunk: usize,
        ms: u64,
    },
    /// Says it has `declared` bytes, sends `prefix`, then goes quiet until the server ends.
    Stall {
        prefix: Vec<u8>,
        declared: usize,
    },
    /// Says it has `declared` bytes, sends `prefix`, then closes.
    CutOff {
        prefix: Vec<u8>,
        declared: usize,
    },
    Redirect {
        status: u16,
        to: String,
    },
    Status(u16),
    /// The file (with `Range` understood) whose first `drops` answers end after `after` bytes of the body that was promised (the
    /// connection is closed on them); the ones after are whole. `drops` is counted down as they happen.
    Flaky {
        body: Vec<u8>,
        drops: Arc<AtomicUsize>,
        after: usize,
    },
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub path: String,
    pub headers: Vec<(String, String)>,
}

impl Hit {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub struct Server {
    pub addr: String,
    routes: Arc<Mutex<HashMap<String, Route>>>,
    hits: Arc<Mutex<Vec<Hit>>>,
    stop: Arc<AtomicBool>,
}

impl Server {
    pub fn start(routes: &[(&str, Route)]) -> Server {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.set_nonblocking(true).unwrap();
        let addr = format!("127.0.0.1:{}", l.local_addr().unwrap().port());
        let routes: Arc<Mutex<HashMap<String, Route>>> =
            Arc::new(Mutex::new(routes.iter().map(|(p, r)| (p.to_string(), r.clone())).collect()));
        let hits = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        {
            let (routes, hits, stop) = (routes.clone(), hits.clone(), stop.clone());
            thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match l.accept() {
                        Ok((s, _)) => {
                            let (routes, hits, stop) = (routes.clone(), hits.clone(), stop.clone());
                            thread::spawn(move || {
                                let _ = serve(s, &routes, &hits, &stop);
                            });
                        }
                        Err(_) => thread::sleep(Duration::from_millis(5)),
                    }
                }
            });
        }
        Server { addr, routes, hits, stop }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    /// `http://127.0.0.1:port`, as an `HF_ENDPOINT`.
    pub fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn set(&self, path: &str, r: Route) {
        self.routes.lock().unwrap().insert(path.to_string(), r);
    }

    pub fn hits(&self) -> Vec<Hit> {
        self.hits.lock().unwrap().clone()
    }

    pub fn hits_for(&self, path: &str) -> Vec<Hit> {
        self.hits().into_iter().filter(|h| h.path == path).collect()
    }

    pub fn clear(&self) {
        self.hits.lock().unwrap().clear();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn reason(s: u16) -> &'static str {
    match s {
        200 => "OK",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        307 => "Temporary Redirect",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

fn serve(mut s: TcpStream, routes: &Mutex<HashMap<String, Route>>, hits: &Mutex<Vec<Hit>>, stop: &AtomicBool) -> std::io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut buf = Vec::new();
    let mut b = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = s.read(&mut b)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&b[..n]);
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = text.split("\r\n");
    let first = lines.next().unwrap_or("");
    let path = first.split(' ').nth(1).unwrap_or("/").to_string();
    let headers: Vec<(String, String)> = lines
        .take_while(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .collect();
    let range = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("range"))
        .and_then(|(_, v)| v.strip_prefix("bytes="))
        .and_then(|v| v.strip_suffix('-'))
        .and_then(|v| v.parse::<usize>().ok());
    hits.lock().unwrap().push(Hit { path: path.clone(), headers });
    let route = routes.lock().unwrap().get(&path).cloned();
    let head = |status: u16, extra: &str, len: usize| {
        format!("HTTP/1.1 {status} {}\r\n{extra}Content-Length: {len}\r\nConnection: close\r\n\r\n", reason(status))
    };
    match route {
        None => s.write_all(head(404, "", 0).as_bytes()),
        Some(Route::Status(c)) => s.write_all(head(c, "", 0).as_bytes()),
        Some(Route::Redirect { status, to }) => s.write_all(head(status, &format!("Location: {to}\r\n"), 0).as_bytes()),
        Some(Route::NoRange(body)) => {
            s.write_all(head(200, "", body.len()).as_bytes())?;
            s.write_all(&body)
        }
        Some(Route::File(body)) => ranged(&mut s, &body, range, None, None, stop),
        Some(Route::Slow { body, chunk, ms }) => ranged(&mut s, &body, range, Some((chunk, ms)), None, stop),
        Some(Route::Flaky { body, drops, after }) => {
            let dropping = drops.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok();
            ranged(&mut s, &body, range, None, dropping.then_some(after), stop)
        }
        Some(Route::Stall { prefix, declared }) => {
            s.write_all(head(200, "", declared).as_bytes())?;
            s.write_all(&prefix)?;
            s.flush()?;
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(20));
            }
            Ok(())
        }
        Some(Route::CutOff { prefix, declared }) => {
            s.write_all(head(200, "", declared).as_bytes())?;
            s.write_all(&prefix)?;
            s.flush()
        }
    }
}

/// `cut`: only this many bytes of the body are sent (the head says all of it), and the connection closes.
fn ranged(
    s: &mut TcpStream,
    body: &[u8],
    range: Option<usize>,
    pace: Option<(usize, u64)>,
    cut: Option<usize>,
    stop: &AtomicBool,
) -> std::io::Result<()> {
    let total = body.len();
    let (status, extra, from) = match range {
        Some(r) if r >= total => {
            let h = format!(
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            return s.write_all(h.as_bytes());
        }
        Some(r) => (206, format!("Content-Range: bytes {r}-{}/{total}\r\n", total - 1), r),
        None => (200, String::new(), 0),
    };
    let h = format!("HTTP/1.1 {status} {}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n", reason(status), total - from);
    s.write_all(h.as_bytes())?;
    if let Some(n) = cut {
        s.write_all(&body[from..(from + n).min(total)])?;
        return s.flush();
    }
    match pace {
        None => s.write_all(&body[from..]),
        Some((chunk, ms)) => {
            for c in body[from..].chunks(chunk) {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                s.write_all(c)?;
                s.flush()?;
                thread::sleep(Duration::from_millis(ms));
            }
            Ok(())
        }
    }
}

/// Bytes that are not all the same (so that a wrong splice shows).
pub fn data(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add((i >> 8) as u8).wrapping_add(seed)).collect()
}

pub fn sha(b: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(b);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A `.tar.gz` of (path, body, mode) files.
pub fn targz(files: &[(&str, &[u8], u32)], links: &[(&str, &str)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for (p, body, mode) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(body.len() as u64);
        h.set_mode(*mode);
        h.set_cksum();
        tar.append_data(&mut h, p, *body).unwrap();
    }
    for (p, target) in links {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        h.set_mode(0o777);
        tar.append_link(&mut h, p, target).unwrap();
    }
    let raw = tar.into_inner().unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&raw).unwrap();
    gz.finish().unwrap()
}

/// A tar entry whose name is written into the header as it is (the builder refuses `..`).
pub fn evil_tar(name: &str, body: &[u8]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_size(body.len() as u64);
    h.set_mode(0o644);
    h.set_entry_type(tar::EntryType::Regular);
    {
        let g = h.as_gnu_mut().unwrap();
        g.name[..name.len()].copy_from_slice(name.as_bytes());
    }
    h.set_cksum();
    tar.append(&h, body).unwrap();
    let raw = tar.into_inner().unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&raw).unwrap();
    gz.finish().unwrap()
}

/// A tar with a symlink whose target is written as it is.
pub fn evil_link_tar(name: &str, target: &str) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_size(0);
    h.set_mode(0o777);
    h.set_entry_type(tar::EntryType::Symlink);
    {
        let g = h.as_gnu_mut().unwrap();
        g.name[..name.len()].copy_from_slice(name.as_bytes());
        g.linkname[..target.len()].copy_from_slice(target.as_bytes());
    }
    h.set_cksum();
    tar.append(&h, &[][..]).unwrap();
    let raw = tar.into_inner().unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&raw).unwrap();
    gz.finish().unwrap()
}

/// A `.zip` of (name, body) files, stored. `evil` names are written as they are.
pub fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).unix_permissions(0o644);
    for (n, b) in files {
        w.start_file(*n, o).unwrap();
        w.write_all(b).unwrap();
    }
    w.finish().unwrap().into_inner()
}

use grayling_fetch::pins::{Archive, PinFile, Pins};
use grayling_fetch::{FetchCommand, Overrides, Platform, Setup};
use std::path::PathBuf;

pub const BIN: &str = env!("CARGO_BIN_EXE_grayling-fetch");

pub fn pin(name: &str, body: &[u8]) -> PinFile {
    PinFile { from: name.into(), name: name.into(), bytes: body.len() as u64, sha256: sha(body) }
}

/// Two revisions of a small model: `a.bin` and `replay/c.bin` stay the same, `b.json` changes (to the same size), `d.txt` is the same
/// size but another file.
pub fn small_model(rev: &str) -> Vec<(String, Vec<u8>)> {
    let v = if rev.starts_with("r1") { "one" } else { "two" };
    vec![
        ("a.bin".into(), vec![b'A'; 5000]),
        ("replay/c.bin".into(), vec![b'C'; 3000]),
        ("b.json".into(), format!("{{\"v\":\"{v}\"}}").into_bytes()),
        ("d.txt".into(), v.as_bytes().to_vec()),
    ]
}

pub fn small_pins(rev: &str) -> (Vec<PinFile>, Vec<(String, Vec<u8>)>) {
    let files = small_model(rev);
    (files.iter().map(|(n, b)| pin(n, b)).collect(), files)
}

/// Pins for tests: a small model of four files at revision `rev`, a language model of two sizes, and archives for llama.cpp and uv for the
/// system the tests run on (served at `/llama/<tag>/<name>` and `/uv/<version>/<name>`).
pub fn test_pins(rev: &str, llama: Option<(&str, &[u8])>, uv: Option<(&str, &[u8])>, base: &str) -> Pins {
    let (small_files, _) = small_pins(rev);
    let mut p = Pins::real();
    p.small_repo = "test/small".into();
    p.small_revision = rev.into();
    // No word list unless a test asks for one (the real pins name the published list's revision).
    p.words_revision = String::new();
    // No sentence-correction release either (tests/correct.rs names its own).
    p.correct_revision = String::new();
    p.small_needs = small_files.iter().map(|f| f.name.clone()).collect();
    p.small_files = small_files;
    p.gguf_repo = "test/gguf".into();
    p.gguf_revision = "gggggggggggggggggggg".into();
    p.gguf_q8 = pin("m-q8.gguf", &gguf_body(8));
    p.gguf_q4 = pin("m-q4.gguf", &gguf_body(4));
    p.llama_tag = "b1".into();
    p.llama_url_base = format!("{base}/llama");
    p.uv_version = "9.9.9".into();
    p.uv_url_base = format!("{base}/uv");
    let key = Platform::current().key();
    p.llama_assets.clear();
    p.uv_assets.clear();
    if let Some((n, b)) = llama {
        p.llama_assets.insert(key.clone(), Archive { name: n.into(), bytes: b.len() as u64, sha256: sha(b) });
    }
    if let Some((n, b)) = uv {
        p.uv_assets.insert(key, Archive { name: n.into(), bytes: b.len() as u64, sha256: sha(b) });
    }
    p
}

pub fn gguf_body(q: u8) -> Vec<u8> {
    data(200_000 + q as usize, q)
}

/// A server with what `test_pins` names, and a `Setup` over temporary folders that uses it (and no Hydor cache, no overrides).
pub struct Fixture {
    pub dir: tempfile::TempDir,
    pub data: PathBuf,
    pub cache: PathBuf,
    pub server: Server,
    pub setup: Setup,
    pub llama_archive: Vec<u8>,
    pub uv_archive: Vec<u8>,
}

/// The word list the tests' small model has, at this revision of its repository.
pub const WORDS_REV: &str = "0123456789abcdef0123456789abcdef01234567";

pub fn words_body() -> Vec<u8> {
    data(7000, 9)
}

pub fn fixture(rev: &str) -> Fixture {
    fixture_with(rev, false)
}

/// `fixture`, and with `words` the small model's repository has a word list (at `WORDS_REV`), which the pins name.
pub fn fixture_with(rev: &str, words: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let (data, cache) = (dir.path().join("data"), dir.path().join("cache"));
    let llama_name = format!("llama-b1/{}", exe("llama-server"));
    let llama_archive = targz(&[(llama_name.as_str(), b"#!/bin/sh\necho llama\n", 0o644), ("llama-b1/libx.so", b"x", 0o644)], &[]);
    let uv_name = format!("uv-x/{}", exe("uv"));
    let uv_archive = targz(&[(uv_name.as_str(), b"#!/bin/sh\necho uv 9.9.9\n", 0o644), ("uv-x/uvx", b"x", 0o644)], &[]);
    let server = Server::start(&[]);
    let (small, files) = small_pins(rev);
    let _ = small;
    for (name, body) in &files {
        server.set(&format!("/test/small/resolve/{rev}/{name}"), Route::File(body.clone()));
    }
    for q in [8u8, 4] {
        server.set(&format!("/test/gguf/resolve/gggggggggggggggggggg/m-q{q}.gguf"), Route::File(gguf_body(q)));
    }
    server.set("/llama/b1/llama-x.tar.gz", Route::File(llama_archive.clone()));
    server.set("/uv/9.9.9/uv-x.tar.gz", Route::File(uv_archive.clone()));
    let mut pins = test_pins(rev, Some(("llama-x.tar.gz", &llama_archive)), Some(("uv-x.tar.gz", &uv_archive)), &server.base());
    if words {
        pins.words = pin("words.bin", &words_body());
        pins.words_revision = WORDS_REV.into();
        server.set(&format!("/test/small/resolve/{WORDS_REV}/words.bin"), Route::File(words_body()));
    }
    let setup = Setup::new(&data, &cache)
        .with_fetch(FetchCommand::new(BIN))
        .with_pins(pins)
        .with_overrides(Overrides { hf_endpoint: Some(server.base()), ..Default::default() })
        .with_hydor_cache(None)
        .with_hydor_llama(None)
        .with_stall_secs(5)
        .with_retry_waits(vec![]);
    Fixture { dir, data, cache, server, setup, llama_archive, uv_archive }
}

/// Detail lines, as the tests hear them.
#[derive(Clone, Default)]
pub struct Lines(pub Arc<Mutex<Vec<String>>>);

impl Lines {
    pub fn sink(&self) -> impl Fn(&str) + Send + Sync + 'static {
        let l = self.0.clone();
        move |s: &str| l.lock().unwrap().push(s.to_string())
    }
    pub fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
    pub fn has(&self, prefix: &str) -> bool {
        self.all().iter().any(|l| l.starts_with(prefix))
    }
}

#[cfg(unix)]
pub fn alive(pid: &str) -> bool {
    std::process::Command::new("kill").args(["-0", pid]).stderr(std::process::Stdio::null()).status().unwrap().success()
}

/// A program's file name on this system (`llama-server.exe` on Windows).
pub fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

/// Makes `dir` (and the marks in it) look last used `ago` ago.
pub fn age(dir: &std::path::Path, ago: Duration) {
    let t = std::time::SystemTime::now() - ago;
    for f in ["", ".used", ".complete"] {
        if let Ok(h) = open_for_times(&dir.join(f)) {
            let _ = h.set_modified(t);
        }
    }
}

#[cfg(not(windows))]
fn open_for_times(p: &std::path::Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(p)
}

/// On Windows a folder opens only with backup semantics, and its time is set through the attributes access alone.
#[cfg(windows)]
fn open_for_times(p: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    std::fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(p)
}

/// A shell script that is a program.
#[cfg(unix)]
pub fn script(path: &std::path::Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}
