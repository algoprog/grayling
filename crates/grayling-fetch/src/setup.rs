//! The engine host's side of setting things up: where things are, what is already on the computer, and the plans for what is not. No
//! network code: every download is a plan given to the `grayling fetch` child ([`crate::run`]).
//!
//! A port of Hydor's `server/suggest/setup.ts` (the small model's release, llama.cpp, the language model's GGUF) with uv in place of a
//! system Python (python.rs). All the `prepare_*` functions block the calling thread (the host calls them from threads of its own),
//! report what they are doing as a line of text through a callback, can be cancelled, and are single-flight: a second call for what
//! is already being made waits for the first and gets its result.

use crate::download::{DISK_MARGIN, free_bytes, sha256_file};
use crate::flight::{Flights, single};
use crate::pins::{PinFile, Pins, system_key};
use crate::plan::{Phase, Plan, PlanFile, Progress, STALL_SECS, Unpack};
use crate::run::{FetchCommand, run_child};
use crate::verified::Verified;
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

/// How long an older release's folder is kept after the last time any copy of the app used it (two copies on other revisions can
/// share one cache).
pub const RELEASE_KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

/// Why something was not set up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupError {
    /// Cancelled.
    Stopped,
    /// A sentence for the person.
    Failed(String),
}

impl SetupError {
    pub fn failed(s: impl Into<String>) -> SetupError {
        SetupError::Failed(s.into())
    }
}

impl fmt::Display for SetupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SetupError::Stopped => f.write_str("Stopped"),
            SetupError::Failed(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for SetupError {}

impl From<crate::download::FetchError> for SetupError {
    fn from(e: crate::download::FetchError) -> Self {
        match e {
            crate::download::FetchError::Stopped => SetupError::Stopped,
            crate::download::FetchError::Failed(s) => SetupError::Failed(s),
        }
    }
}

/// Stops a set-up (clone it to cancel from another thread).
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Where a detail line goes ("Downloading the small model: 12 of 195 MB").
pub type Report = Arc<dyn Fn(&str) + Send + Sync>;

/// What is being downloaded, for [`Setup::download_bytes_now`]: the numbers beside the detail line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetching {
    Small,
    Llm,
    Llama,
}

/// The bytes of the download under way: which, how many are there, of how many.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FetchBytes {
    pub what: Fetching,
    pub done: u64,
    pub total: u64,
}

/// Which size of the language model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quant {
    Q8,
    Q4,
}

impl Quant {
    pub fn as_str(self) -> &'static str {
        match self {
            Quant::Q8 => "q8",
            Quant::Q4 => "q4",
        }
    }
    pub fn parse(s: &str) -> Option<Quant> {
        match s {
            "q8" => Some(Quant::Q8),
            "q4" => Some(Quant::Q4),
            _ => None,
        }
    }
}

/// The environment variables that put something of the person's own in place of what is downloaded (Hydor's `HYDOR_SUGGEST_*`).
#[derive(Clone, Debug, Default)]
pub struct Overrides {
    /// `GRAYLING_MODEL_DIR`: a folder that holds the small model's files, used as it is (nothing is downloaded, linked or removed in it).
    pub model_dir: Option<PathBuf>,
    /// `GRAYLING_GGUF`: the language model's file, used as it is.
    pub gguf: Option<PathBuf>,
    /// `GRAYLING_LLAMA_SERVER`: a `llama-server` program, used as it is.
    pub llama_server: Option<PathBuf>,
    /// `GRAYLING_PYTHON`: a Python for learning, used as it is (for both the processor and the graphics card).
    pub python: Option<PathBuf>,
    /// `GRAYLING_CORRECT_DIR`: a folder that holds the sentence-correction files (the adapter's `.gguf`, `gate.json`, `vocab.bin`), used
    /// as they are (nothing is downloaded, linked or removed in it).
    pub correct_dir: Option<PathBuf>,
    /// `HF_ENDPOINT`: a mirror of Hugging Face (`https://…`).
    pub hf_endpoint: Option<String>,
}

impl Overrides {
    pub fn from_env() -> Overrides {
        Overrides::from_lookup(|k| std::env::var(k).ok())
    }

    /// The same from any lookup (an empty value is no value).
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Overrides {
        let get = |k: &str| lookup(k).filter(|v| !v.is_empty());
        Overrides {
            model_dir: get("GRAYLING_MODEL_DIR").map(PathBuf::from),
            gguf: get("GRAYLING_GGUF").map(PathBuf::from),
            llama_server: get("GRAYLING_LLAMA_SERVER").map(PathBuf::from),
            python: get("GRAYLING_PYTHON").map(PathBuf::from),
            correct_dir: get("GRAYLING_CORRECT_DIR").map(PathBuf::from),
            hf_endpoint: get("HF_ENDPOINT"),
        }
    }
}

/// The system, as Rust names it (`std::env::consts`): `linux`, `macos`, `windows`; `x86_64`, `aarch64`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Platform {
    pub os: String,
    pub arch: String,
}

impl Platform {
    pub fn current() -> Platform {
        Platform { os: std::env::consts::OS.into(), arch: std::env::consts::ARCH.into() }
    }
    pub fn new(os: &str, arch: &str) -> Platform {
        Platform { os: os.into(), arch: arch.into() }
    }
    pub fn windows(&self) -> bool {
        self.os == "windows"
    }
    /// `linux-x64`, `darwin-arm64`, `win32-x64`: how the pins name a system.
    pub fn key(&self) -> String {
        system_key(&self.os, &self.arch)
    }
    /// The name of a program on this system (`llama-server.exe` on Windows).
    pub fn exe(&self, name: &str) -> String {
        if self.windows() { format!("{name}.exe") } else { name.to_string() }
    }
}

/// Hydor's cache for models (`~/.cache/hydor/suggest`, `~/Library/Caches/hydor/suggest`, `%LOCALAPPDATA%\hydor\cache\suggest`): where an earlier
/// Hydor left the small model and the language model. Read, never written.
pub fn hydor_cache_dir(p: &Platform) -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = || var("HOME").or_else(|| var("USERPROFILE"));
    let base = if p.windows() {
        var("LOCALAPPDATA").or_else(|| home().map(|h| h.join("AppData").join("Local")))?.join("hydor").join("cache")
    } else if p.os == "macos" {
        home()?.join("Library").join("Caches").join("hydor")
    } else {
        var("XDG_CACHE_HOME").or_else(|| home().map(|h| h.join(".cache")))?.join("hydor")
    };
    Some(base.join("suggest"))
}

use crate::pins::{CORRECT_PREFIX, GGUF_PREFIX, RELEASE_PREFIX, folder_name};
const HYDOR_RELEASE_PREFIX: &str = "hydor-suggest-49m-";

pub(crate) fn mb(n: u64) -> u64 {
    (n as f64 / (1u64 << 20) as f64).round() as u64
}

pub(crate) fn gb(n: u64) -> f64 {
    n as f64 / (1u64 << 30) as f64
}

fn read_text(p: &Path) -> Option<String> {
    fs::read_to_string(p).ok()
}

/// The folders in `dir` whose names start with `prefix`, other than `except`.
fn siblings(dir: &Path, prefix: &str, except: Option<&Path>) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else { return vec![] };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name().to_string_lossy().starts_with(prefix))
        .map(|e| e.path())
        .filter(|p| Some(p.as_path()) != except)
        .collect();
    v.sort();
    v
}

/// Whether the file at `p` has the size and SHA-256 of `f`: its hash is taken once and remembered (see `verified.rs`).
fn is_file_of(p: &Path, f: &PinFile, verified: &Verified) -> bool {
    if !fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() == f.bytes) {
        return false;
    }
    if let Some(h) = verified.known(p) {
        return h.eq_ignore_ascii_case(&f.sha256);
    }
    match sha256_file(p) {
        Ok(h) => {
            verified.remember(p, &h);
            h.eq_ignore_ascii_case(&f.sha256)
        }
        Err(_) => false,
    }
}

/// The file of one of `sources` that is the same as `f` (the same size and SHA-256), or None.
fn same_file_in(sources: &[PathBuf], f: &PinFile, cancel: &Cancel, verified: &Verified) -> Option<PathBuf> {
    for s in sources {
        if cancel.is_cancelled() {
            return None;
        }
        let p = s.join(&f.name);
        if is_file_of(&p, f, verified) {
            return Some(p);
        }
    }
    None
}

/// The sentence-correction files, where they are (see [`Setup::correct_paths`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorrectPaths {
    pub adapter: PathBuf,
    pub gate: PathBuf,
    pub vocab: PathBuf,
}

/// Puts the file `from` at `dest` without downloading it: a hard link (no room needed), else a copy under a temporary name that takes its
/// own only when whole (a name ending in `.part` would be taken for a download cut short). False when neither worked.
pub fn bring_in(from: &Path, dest: &Path) -> bool {
    if let Some(d) = dest.parent() {
        let _ = fs::create_dir_all(d);
    }
    if fs::hard_link(from, dest).is_err() {
        let mut t = dest.as_os_str().to_owned();
        t.push(".copying");
        let tmp = PathBuf::from(t);
        if fs::copy(from, &tmp).and_then(|_| fs::rename(&tmp, dest)).is_err() {
            let _ = fs::remove_file(&tmp);
            return false;
        }
    }
    let mut part = dest.as_os_str().to_owned();
    part.push(".part");
    let _ = fs::remove_file(PathBuf::from(part));
    true
}

/// A folder's files, linked (else copied) into `to`; symbolic links are made again.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let t = e.file_type()?;
        if t.is_dir() {
            copy_tree(&src, &dst)?;
        } else if t.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(fs::read_link(&src)?, &dst)?;
            #[cfg(not(unix))]
            let _ = &dst;
        } else if fs::hard_link(&src, &dst).is_err() {
            fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// The newest time of a release folder's use: the latest of its own, its `.used` and its `.complete` (a folder being downloaded into
/// counts as in use).
fn last_used(dir: &Path) -> SystemTime {
    ["", ".used", ".complete"]
        .iter()
        .filter_map(|f| fs::metadata(dir.join(f)).and_then(|m| m.modified()).ok())
        .max()
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// What [`Setup::adopt_models`] took, and the language model's check that goes on in the background.
pub struct Adopted {
    /// What was taken at once (the small model).
    pub done: Vec<String>,
    /// The thread that checks and links the language model's files; its result is what it took. Dropping it leaves it running.
    pub later: Option<std::thread::JoinHandle<Vec<String>>>,
}

/// `f` of each of `items`, a few at a time, in the order of `items`.
fn parallel<T: Sync, R: Send>(items: &[T], threads: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::atomic::AtomicUsize;
    let next = AtomicUsize::new(0);
    let out: std::sync::Mutex<Vec<Option<R>>> = std::sync::Mutex::new((0..items.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..threads.min(items.len()).max(1) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= items.len() {
                        break;
                    }
                    let r = f(&items[i]);
                    out.lock().unwrap()[i] = Some(r);
                }
            });
        }
    });
    out.into_inner().unwrap().into_iter().map(|r| r.expect("every item was done")).collect()
}

/// `GRAYLING_RETRY_MS` (a knob for tests, not documented for people): the waits before the tries again of a failed transfer, in
/// milliseconds, separated by commas (empty: no tries again). Not set, or not numbers: the usual waits.
fn retry_ms_from_env() -> Option<Vec<u64>> {
    let v = std::env::var("GRAYLING_RETRY_MS").ok()?;
    v.split(',').map(str::trim).filter(|p| !p.is_empty()).map(|p| p.parse().ok()).collect()
}

/// Where things are, and the means to bring them.
#[derive(Clone)]
pub struct Setup {
    data: PathBuf,
    cache: PathBuf,
    fetch: FetchCommand,
    pins: Arc<Pins>,
    env: Overrides,
    platform: Platform,
    hydor_cache: Option<PathBuf>,
    hydor_llama: Option<PathBuf>,
    stall_secs: u64,
    /// The waits before the tries again of a failed transfer, in milliseconds (None: the usual); for tests.
    retry_ms: Option<Vec<u64>>,
    /// The download address the person chose in the settings (empty: none). It is read at each download, so a change is used by the next one.
    mirror: Arc<std::sync::RwLock<String>>,
    flights: Flights,
    /// What was hashed already (`<cache>/.verified.json`).
    verified: Arc<Verified>,
    /// The bytes of the download under way (set where the detail line is, cleared when a set-up ends).
    now: Arc<std::sync::Mutex<Option<FetchBytes>>>,
}

impl Setup {
    /// `data`: the data folder (the llama.cpp and uv programs, the Python environments, downloads in progress); `cache`: the cache
    /// (the small model's release and the language model, which several data folders can share). The child is this very program
    /// run as `grayling fetch` ([`Setup::with_fetch`] says another).
    pub fn new(data: impl Into<PathBuf>, cache: impl Into<PathBuf>) -> Setup {
        let platform = Platform::current();
        let cache: PathBuf = cache.into();
        Setup {
            verified: Arc::new(Verified::new(cache.join(".verified.json"))),
            data: data.into(),
            cache,
            fetch: FetchCommand::current(),
            pins: Arc::new(Pins::real()),
            env: Overrides::from_env(),
            hydor_cache: hydor_cache_dir(&platform),
            platform,
            hydor_llama: None,
            stall_secs: STALL_SECS,
            retry_ms: retry_ms_from_env(),
            mirror: Arc::default(),
            flights: Flights::default(),
            now: Arc::default(),
        }
    }

    /// The bytes of the download under way (None when nothing is being downloaded).
    pub fn download_bytes_now(&self) -> Option<FetchBytes> {
        *self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn note_bytes(&self, what: Fetching, done: u64, total: u64) {
        *self.now.lock().unwrap_or_else(|e| e.into_inner()) = Some(FetchBytes { what, done, total });
    }

    fn clear_bytes(&self) {
        *self.now.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    pub fn with_fetch(mut self, f: FetchCommand) -> Setup {
        self.fetch = f;
        self
    }
    pub fn with_pins(mut self, p: Pins) -> Setup {
        self.pins = Arc::new(p);
        self
    }
    pub fn with_overrides(mut self, o: Overrides) -> Setup {
        self.env = o;
        self
    }
    pub fn with_platform(mut self, p: Platform) -> Setup {
        self.platform = p;
        self
    }
    /// Where an earlier Hydor left its models (see [`hydor_cache_dir`]); None: nowhere.
    pub fn with_hydor_cache(mut self, d: Option<PathBuf>) -> Setup {
        self.hydor_cache = d;
        self
    }
    /// Hydor's `<DATA_DIR>/suggest/llama/<tag>`, when the caller knows it: a llama.cpp that is there is taken instead of downloaded.
    pub fn with_hydor_llama(mut self, d: Option<PathBuf>) -> Setup {
        self.hydor_llama = d;
        self
    }
    /// No data for this many seconds is a stalled download (60).
    pub fn with_stall_secs(mut self, s: u64) -> Setup {
        self.stall_secs = s;
        self
    }

    /// The waits before each new try of a transfer that failed for a reason that passes (the usual are 2, 5, 15, 30 and 60 seconds).
    pub fn with_retry_waits(mut self, ms: Vec<u64>) -> Setup {
        self.retry_ms = Some(ms);
        self
    }

    /// The address downloads come from (`https://…`, a mirror of Hugging Face): it wins over `HF_ENDPOINT`; empty: neither it nor the
    /// variable is in the way. Every file is checked against its pinned size and SHA-256, so a mirror cannot change what is used. The next
    /// download uses it.
    pub fn set_mirror(&self, mirror: &str) {
        *self.mirror.write().unwrap_or_else(|e| e.into_inner()) = mirror.trim().to_string();
    }

    pub fn data_dir(&self) -> &Path {
        &self.data
    }
    pub fn cache_dir(&self) -> &Path {
        &self.cache
    }
    pub fn platform(&self) -> &Platform {
        &self.platform
    }
    pub fn pins(&self) -> &Pins {
        &self.pins
    }
    pub(crate) fn overrides(&self) -> &Overrides {
        &self.env
    }

    // ---- where things are --------------------------------------------------------------------------------------

    /// The small model's folder: `GRAYLING_MODEL_DIR`, else the pinned release in the cache.
    pub fn release_dir(&self) -> PathBuf {
        match &self.env.model_dir {
            Some(d) => d.clone(),
            None => self.cache.join(folder_name(RELEASE_PREFIX, &self.pins.small_revision)),
        }
    }

    /// What the personal model is learnt from: the release's revision, or `dir:<path>` for a folder of one's own.
    pub fn base_id(&self) -> String {
        match &self.env.model_dir {
            Some(d) => format!("dir:{}", d.display()),
            None => self.pins.small_revision.clone(),
        }
    }

    /// Whether the small model is a folder of one's own (`GRAYLING_MODEL_DIR`): the pinned thresholds were not measured for it.
    pub fn own_release(&self) -> bool {
        self.env.model_dir.is_some()
    }

    /// Why the small model cannot run: its folder lacks a file or it is not downloaded whole; None when it is there.
    pub fn problem(&self) -> Option<String> {
        let dir = self.release_dir();
        if self.env.model_dir.is_some() {
            let miss = self.pins.small_needs.iter().find(|f| !dir.join(f).exists())?;
            return Some(format!("The model folder (GRAYLING_MODEL_DIR) has no {miss}"));
        }
        let whole = read_text(&dir.join(".complete")).as_deref() == Some(self.pins.small_revision.as_str())
            && self.pins.small_files.iter().all(|f| dir.join(&f.name).exists());
        if whole { None } else { Some("The word-suggestion model is not downloaded yet".into()) }
    }

    /// The small model is there.
    pub fn ready(&self) -> bool {
        self.problem().is_none()
    }

    /// The word list, when it is there: the release folder's `words.bin` (of the pinned size; in a folder of one's own, any file of that name).
    pub fn words_path(&self) -> Option<PathBuf> {
        let p = self.release_dir().join(&self.pins.words.name);
        let fits = if self.env.model_dir.is_some() {
            p.is_file()
        } else {
            fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() == self.pins.words.bytes)
        };
        fits.then_some(p)
    }

    /// Whether the word list is to be fetched: it is published (its revision is known), not there, and the small model is not a folder of
    /// one's own.
    pub fn words_missing(&self) -> bool {
        self.env.model_dir.is_none() && crate::pins::words_published(&self.pins.words_revision) && self.words_path().is_none()
    }

    /// The sentence-correction release's folder: `GRAYLING_CORRECT_DIR`, else the pinned release in the cache.
    pub fn correct_dir(&self) -> PathBuf {
        match &self.env.correct_dir {
            Some(d) => d.clone(),
            None => self.cache.join(folder_name(CORRECT_PREFIX, &self.pins.correct_revision)),
        }
    }

    /// The pinned file of the sentence-correction release called `name`, or (`.gguf`) the adapter, whatever it is called.
    fn correct_pin(&self, name: &str) -> Option<&PinFile> {
        self.pins.correct_files.iter().find(|f| if name == ".gguf" { f.name.ends_with(".gguf") } else { f.name == name })
    }

    /// The sentence-correction files, when all three are there. In the pinned release they are of the pinned sizes; in a folder of one's own
    /// (`GRAYLING_CORRECT_DIR`) `gate.json` and `vocab.bin` are any such files, and the adapter is the pinned name or else the only `.gguf`.
    pub fn correct_paths(&self) -> Option<CorrectPaths> {
        let dir = self.correct_dir();
        if self.env.correct_dir.is_some() {
            let adapter = match self.correct_pin(".gguf").map(|f| dir.join(&f.name)) {
                Some(p) if p.is_file() => p,
                _ => {
                    let mut ggufs: Vec<PathBuf> = fs::read_dir(&dir)
                        .ok()?
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| p.extension().is_some_and(|x| x == "gguf") && p.is_file())
                        .collect();
                    if ggufs.len() != 1 {
                        return None;
                    }
                    ggufs.remove(0)
                }
            };
            let (gate, vocab) = (dir.join("gate.json"), dir.join("vocab.bin"));
            return (gate.is_file() && vocab.is_file()).then_some(CorrectPaths { adapter, gate, vocab });
        }
        if !crate::pins::words_published(&self.pins.correct_revision) {
            return None;
        }
        let whole =
            self.pins.correct_files.iter().all(|f| fs::metadata(dir.join(&f.name)).is_ok_and(|m| m.is_file() && m.len() == f.bytes));
        if !whole || self.pins.correct_files.len() != 3 {
            return None;
        }
        let at = |n: &str| self.correct_pin(n).map(|f| dir.join(&f.name));
        Some(CorrectPaths { adapter: at(".gguf")?, gate: at("gate.json")?, vocab: at("vocab.bin")? })
    }

    /// The sentence-correction release is published (its revision is known), not here, and no folder of one's own is named: it is to be fetched.
    pub fn correct_missing(&self) -> bool {
        self.env.correct_dir.is_none() && crate::pins::words_published(&self.pins.correct_revision) && self.correct_paths().is_none()
    }

    /// Whether the sentence-correction release is published (or a folder of one's own is named).
    pub fn correct_published(&self) -> bool {
        self.env.correct_dir.is_some() || crate::pins::words_published(&self.pins.correct_revision)
    }

    pub fn gguf_dir(&self) -> PathBuf {
        self.cache.join(folder_name(GGUF_PREFIX, &self.pins.gguf_revision))
    }

    fn gguf_pin(&self, q: Quant) -> &PinFile {
        match q {
            Quant::Q8 => &self.pins.gguf_q8,
            Quant::Q4 => &self.pins.gguf_q4,
        }
    }

    /// The language model's file for a size: `GRAYLING_GGUF` (used as it is), else the pinned file in the cache; None when it is not there,
    /// or is there and not known to be the right file. A file that someone put there (a download of their own) is taken once its size
    /// and SHA-256 are the pinned ones: that is checked by `prepare_gguf` (once: what was hashed is remembered, see `verified.rs`), and
    /// this is cheap.
    pub fn gguf_path(&self, q: Quant) -> Option<PathBuf> {
        if let Some(own) = &self.env.gguf {
            return own.exists().then(|| own.clone());
        }
        let pin = self.gguf_pin(q);
        let p = self.gguf_dir().join(&pin.name);
        let right_size = fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() == pin.bytes);
        (right_size && self.verified.known(&p).is_some_and(|h| h.eq_ignore_ascii_case(&pin.sha256))).then_some(p)
    }

    pub fn llama_folder(&self) -> PathBuf {
        self.data.join("llama").join(&self.pins.llama_tag)
    }

    /// `llama-server`: `GRAYLING_LLAMA_SERVER`, else the pinned build in the data folder; None when there is none yet.
    pub fn llama_binary(&self) -> Option<PathBuf> {
        if let Some(own) = &self.env.llama_server {
            return own.exists().then(|| own.clone());
        }
        let p = self.llama_folder().join(self.platform.exe("llama-server"));
        p.exists().then_some(p)
    }

    /// Why there is no `llama-server` for this system (llama.cpp has no ready-made build for it and none is given); None when there is.
    pub fn llama_unavailable(&self) -> Option<String> {
        if self.env.llama_server.is_some() || self.pins.llama_assets.contains_key(&self.platform.key()) {
            return None;
        }
        Some(format!("llama.cpp has no ready-made build for {} {}: set GRAYLING_LLAMA_SERVER to one", self.platform.os, self.platform.arch))
    }

    pub fn uv_folder(&self) -> PathBuf {
        self.data.join("uv").join(&self.pins.uv_version)
    }

    /// The pinned uv program, when it is there.
    pub fn uv(&self) -> Option<PathBuf> {
        let p = self.uv_folder().join(self.platform.exe("uv"));
        p.exists().then_some(p)
    }

    fn downloads_dir(&self) -> PathBuf {
        self.data.join("downloads")
    }

    fn hf_base(&self) -> String {
        let chosen = self.mirror.read().unwrap_or_else(|e| e.into_inner()).clone();
        let base = if chosen.is_empty() { self.env.hf_endpoint.as_deref().unwrap_or("https://huggingface.co") } else { chosen.as_str() };
        base.trim_end_matches('/').to_string()
    }

    fn hf_url(&self, repo: &str, revision: &str, from: &str) -> String {
        format!("{}/{repo}/resolve/{revision}/{from}", self.hf_base())
    }

    fn plan(&self, files: Vec<PlanFile>) -> Plan {
        Plan { files, stall_secs: self.stall_secs, retry_ms: self.retry_ms.clone() }
    }

    // ---- the cache's housekeeping -------------------------------------------------------------------------------

    /// The folders of other revisions of the small model beside `dir`, in the cache.
    fn other_releases(&self, dir: &Path) -> Vec<PathBuf> {
        siblings(dir.parent().unwrap_or(&self.cache), RELEASE_PREFIX, Some(dir))
    }

    /// Marks the release folder in use (the time in its `.used`; its modification time is what counts), then removes the folders of other
    /// releases that no copy of the app has used for a week, each on its own (a file in use refuses on Windows: the folder stays until
    /// a later start). Nothing for a folder of one's own or a release that is not downloaded whole; never anything in Hydor's cache.
    pub fn tidy(&self) {
        self.tidy_at(SystemTime::now())
    }

    pub fn tidy_at(&self, now: SystemTime) {
        let dir = self.release_dir();
        if self.env.model_dir.is_some() || !dir.join(".complete").exists() {
            return;
        }
        let secs = now.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = fs::write(dir.join(".used"), secs.to_string());
        for o in self.other_releases(&dir) {
            if now.duration_since(last_used(&o)).is_ok_and(|age| age > RELEASE_KEEP) {
                let _ = fs::remove_dir_all(&o);
            }
        }
    }

    /// About how many bytes setting up still downloads: the small model's files that are not there, and, with `llm`, the language model's
    /// file of that size and llama.cpp when they are not there either (what an earlier Hydor left that could be linked is not counted:
    /// it is not known without reading it).
    pub fn download_bytes(&self, llm: Option<Quant>) -> u64 {
        let mut n = 0;
        if self.env.model_dir.is_none() {
            let dir = self.release_dir();
            n += self.pins.small_files.iter().filter(|f| !dir.join(&f.name).exists()).map(|f| f.bytes).sum::<u64>();
            if self.words_missing() {
                n += self.pins.words.bytes;
            }
        }
        if let Some(q) = llm {
            if self.correct_missing() {
                n += self.pins.correct_files.iter().map(|f| f.bytes).sum::<u64>();
            }
            if self.gguf_path(q).is_none() {
                n += self.gguf_pin(q).bytes;
            }
            if self.llama_binary().is_none()
                && let Some(a) = self.pins.llama_assets.get(&self.platform.key())
            {
                n += a.bytes;
            }
        }
        n
    }

    /// Takes over the models an earlier Hydor downloaded (its cache folder, `~/.cache/hydor/suggest`: the folder that holds the model
    /// folders): what is there with the same size and SHA-256 as the pinned files is linked (else copied) into this cache, and nothing is
    /// downloaded. The small model is whole only when every file was found (they are checked a few at a time; what was checked once is
    /// remembered, see `verified.rs`), and that is all this waits for. The language model's file is checked and linked in the
    /// background (`Adopted::later`, one thread; a request for the file meanwhile waits for it instead of downloading it).
    pub fn adopt_models(&self, from: &Path) -> Adopted {
        let cancel = Cancel::new();
        let mut done = Vec::new();
        if self.env.model_dir.is_none() && !self.ready() {
            let dir = self.release_dir();
            let mut sources = siblings(from, HYDOR_RELEASE_PREFIX, None);
            sources.extend(siblings(from, RELEASE_PREFIX, None));
            let files: Vec<&PinFile> = self.pins.small_files.iter().filter(|f| !dir.join(&f.name).exists()).collect();
            let found = parallel(&files, 4, |f| same_file_in(&sources, f, &cancel, &self.verified));
            let mut all = true;
            for (f, src) in files.iter().zip(found) {
                match src {
                    Some(src) if bring_in(&src, &dir.join(&f.name)) => {}
                    _ => all = false,
                }
            }
            // (A folder that was whole already, with all its files in place, is whole.)
            let whole = all && self.pins.small_files.iter().all(|f| dir.join(&f.name).exists());
            if whole && fs::write(dir.join(".complete"), &self.pins.small_revision).is_ok() {
                done.push("small model".to_string());
            }
        }
        let mut later = None;
        if self.env.gguf.is_none() {
            let sources = siblings(from, GGUF_PREFIX, None);
            if !sources.is_empty() && [Quant::Q8, Quant::Q4].iter().any(|q| self.gguf_path(*q).is_none()) {
                let me = self.clone();
                let (tx, rx) = std::sync::mpsc::channel::<()>();
                later = Some(std::thread::spawn(move || {
                    let took = std::sync::Mutex::new(Vec::new());
                    for q in [Quant::Q8, Quant::Q4] {
                        let r = me.single(
                            &format!("gguf-{}", q.as_str()),
                            |_| {},
                            &Cancel::new(),
                            |_| {
                                // (The check is in flight now: a request for the file from here on waits for it.)
                                let _ = tx.send(());
                                let f = me.gguf_pin(q);
                                // (A file that is there and right but was never checked is checked now, not copied over.)
                                if me.gguf_path(q).is_some() || is_file_of(&me.gguf_dir().join(&f.name), f, &me.verified) {
                                    return Ok(());
                                }
                                if let Some(src) = same_file_in(&sources, f, &Cancel::new(), &me.verified)
                                    && bring_in(&src, &me.gguf_dir().join(&f.name))
                                {
                                    me.verified.remember(&me.gguf_dir().join(&f.name), &f.sha256);
                                    took.lock().unwrap().push(format!("language model {}", q.as_str()));
                                }
                                Ok(())
                            },
                        );
                        let _ = r;
                    }
                    took.into_inner().unwrap()
                }));
                let _ = rx.recv_timeout(Duration::from_secs(5));
            }
        }
        Adopted { done, later }
    }

    /// Takes over llama.cpp's pinned build from an earlier Hydor's llama folder (`suggest/llama`, one folder for each build, or the
    /// build's own folder): copied beside its place (hard links where it can, else copies, symbolic links made again) and renamed in.
    /// The source is only read: it is left as it was, whatever it is reached through, and a crash leaves either side whole. False when
    /// there is a build already or none of the pinned one there.
    pub fn adopt_llama(&self, dir: &Path) -> Result<bool, SetupError> {
        let out = std::sync::Mutex::new(false);
        self.single(
            "llama",
            |_| {},
            &Cancel::new(),
            |_| {
                *out.lock().unwrap() = self.adopt_llama_now(dir);
                Ok(())
            },
        )?;
        let r = *out.lock().unwrap();
        Ok(r)
    }

    fn adopt_llama_now(&self, dir: &Path) -> bool {
        if self.env.llama_server.is_some() || self.llama_binary().is_some() {
            return false;
        }
        let exe = self.platform.exe("llama-server");
        let tag = &self.pins.llama_tag;
        let from = [dir.join(tag), dir.to_path_buf()].into_iter().find(|d| d.join(&exe).is_file());
        let Some(from) = from else { return false };
        if from == dir && dir.file_name().is_none_or(|n| n.to_string_lossy() != tag.as_str()) {
            return false;
        }
        let folder = self.llama_folder();
        let mut stage = folder.as_os_str().to_owned();
        stage.push(".partial");
        let stage = PathBuf::from(stage);
        let _ = fs::remove_dir_all(&stage);
        let made = copy_tree(&from, &stage).and_then(|_| {
            // (What a stopped set-up left, with no program in it, is in the way.)
            let _ = fs::remove_dir_all(&folder);
            fs::rename(&stage, &folder)
        });
        if made.is_err() {
            let _ = fs::remove_dir_all(&stage);
            return false;
        }
        true
    }

    // ---- setting up ---------------------------------------------------------------------------------------------

    pub(crate) fn single(
        &self,
        key: &str,
        report: impl Fn(&str) + Send + Sync + 'static,
        cancel: &Cancel,
        work: impl Fn(&Report) -> Result<(), SetupError>,
    ) -> Result<(), SetupError> {
        single(&self.flights, key, Arc::new(report), cancel, work)
    }

    /// The small model's release (nothing to do for a folder of one's own: it is an error when it lacks a file). What an older release
    /// of this cache or Hydor's cache has unchanged (same size and SHA-256) is linked or copied, so an update downloads only what
    /// changed; older folders of this cache are removed once no copy has used them for a week ([`Setup::tidy`]).
    pub fn prepare_release(&self, report: impl Fn(&str) + Send + Sync + 'static, cancel: &Cancel) -> Result<(), SetupError> {
        let r = self.single("release", report, cancel, |r| self.make_release(r, cancel));
        self.clear_bytes();
        r
    }

    fn make_release(&self, report: &Report, cancel: &Cancel) -> Result<(), SetupError> {
        let Some(problem) = self.problem() else {
            self.tidy();
            return self.words_after(report, cancel);
        };
        if self.env.model_dir.is_some() {
            return Err(SetupError::Failed(problem));
        }
        let dir = self.release_dir();
        let mut sources = self.other_releases(&dir);
        if let Some(h) = &self.hydor_cache {
            sources.extend(siblings(h, HYDOR_RELEASE_PREFIX, None));
        }
        let missing: Vec<&PinFile> = self.pins.small_files.iter().filter(|f| !dir.join(&f.name).exists()).collect();
        let mut reuse: Vec<(&PinFile, PathBuf)> = vec![];
        if !sources.is_empty() {
            report("Looking for what an older small model has");
            for f in &missing {
                if let Some(from) = same_file_in(&sources, f, cancel, &self.verified) {
                    reuse.push((f, from));
                }
            }
            if cancel.is_cancelled() {
                return Err(SetupError::Stopped);
            }
        }
        let total_all: u64 = self.pins.small_files.iter().map(|f| f.bytes).sum();
        let need: u64 = missing.iter().filter(|f| !reuse.iter().any(|(r, _)| r.name == f.name)).map(|f| f.bytes).sum();
        if free_bytes(&self.cache) < need.saturating_add(DISK_MARGIN) {
            return Err(SetupError::failed(format!("Not enough disk space for the small model ({} MB).", mb(need))));
        }
        fs::create_dir_all(&dir).map_err(|e| SetupError::failed(format!("Could not make the folder {}: {e}", dir.display())))?;
        for f in &self.pins.small_files {
            if let Some(d) = dir.join(&f.name).parent() {
                let _ = fs::create_dir_all(d);
            }
        }
        for (f, from) in &reuse {
            bring_in(from, &dir.join(&f.name));
        }
        let todo: Vec<&PinFile> = missing.into_iter().filter(|f| !dir.join(&f.name).exists()).collect();
        if !todo.is_empty() {
            let files = todo
                .iter()
                .map(|f| PlanFile {
                    url: self.hf_url(&self.pins.small_repo, &self.pins.small_revision, &f.from),
                    dest: dir.join(&f.name).to_string_lossy().into_owned(),
                    bytes: Some(f.bytes),
                    sha256: Some(f.sha256.clone()),
                    unpack: None,
                })
                .collect();
            let base: u64 = self.pins.small_files.iter().filter(|f| !todo.iter().any(|t| t.name == f.name)).map(|f| f.bytes).sum();
            let mut tally = Tally::new(base);
            run_child(&self.fetch, &self.plan(files), cancel, &mut |p| {
                if let Some((done, _)) = tally.update(p) {
                    self.note_bytes(Fetching::Small, done.min(total_all), total_all);
                    report(&if done >= total_all {
                        "Checking the small model".to_string()
                    } else {
                        format!("Downloading the small model: {} of {} MB", mb(done), mb(total_all))
                    });
                }
            })?;
        }
        if let Some(f) = self.pins.small_files.iter().find(|f| !dir.join(&f.name).exists()) {
            return Err(SetupError::failed(format!("The small model's {} is missing after the download", f.name)));
        }
        fs::write(dir.join(".complete"), &self.pins.small_revision)
            .map_err(|e| SetupError::failed(format!("Could not write in {}: {e}", dir.display())))?;
        self.tidy();
        self.words_after(report, cancel)
    }

    /// The word list after the small model: a failure does not stop the set-up (only being stopped does).
    fn words_after(&self, report: &Report, cancel: &Cancel) -> Result<(), SetupError> {
        match self.make_words(report, cancel) {
            Err(SetupError::Stopped) => Err(SetupError::Stopped),
            _ => Ok(()),
        }
    }

    /// The word list beside the small model (a help: suggestions run without it, so a failure here is only reported to the caller, which
    /// goes on).
    pub fn prepare_words(&self, report: impl Fn(&str) + Send + Sync + 'static, cancel: &Cancel) -> Result<(), SetupError> {
        let r = self.single("words", report, cancel, |r| self.make_words(r, cancel));
        self.clear_bytes();
        r
    }

    fn make_words(&self, report: &Report, cancel: &Cancel) -> Result<(), SetupError> {
        if !self.words_missing() {
            return Ok(());
        }
        let f = &self.pins.words;
        let dir = self.release_dir();
        fs::create_dir_all(&dir).map_err(|e| SetupError::failed(format!("Could not make the folder {}: {e}", dir.display())))?;
        // the same file in the folder of an older release
        let sources = self.other_releases(&dir);
        if let Some(from) = same_file_in(&sources, f, cancel, &self.verified)
            && bring_in(&from, &dir.join(&f.name))
        {
            return Ok(());
        }
        if cancel.is_cancelled() {
            return Err(SetupError::Stopped);
        }
        if free_bytes(&self.cache) < f.bytes.saturating_add(DISK_MARGIN) {
            return Err(SetupError::failed(format!("Not enough disk space for the word list ({} MB).", mb(f.bytes))));
        }
        let dest = dir.join(&f.name);
        let plan = self.plan(vec![PlanFile {
            url: self.hf_url(&self.pins.small_repo, &self.pins.words_revision, &f.from),
            dest: dest.to_string_lossy().into_owned(),
            bytes: Some(f.bytes),
            sha256: Some(f.sha256.clone()),
            unpack: None,
        }]);
        let mut tally = Tally::new(0);
        run_child(&self.fetch, &plan, cancel, &mut |p| {
            if let Some((done, _)) = tally.update(p) {
                report(&if done >= f.bytes {
                    "Checking the word list".to_string()
                } else {
                    format!("Downloading the word list: {} of {} MB", mb(done), mb(f.bytes))
                });
            }
        })?;
        if self.words_path().is_some() { Ok(()) } else { Err(SetupError::failed("The word list is missing after the download")) }
    }

    /// The sentence-correction files (nothing to do for a folder of one's own, nor before the release is published): the files that are not
    /// there, from the pinned revision of the repository, each checked against its size and SHA-256.
    pub fn prepare_correct(&self, report: impl Fn(&str) + Send + Sync + 'static, cancel: &Cancel) -> Result<(), SetupError> {
        let r = self.single("correct", report, cancel, |r| self.make_correct(r, cancel));
        self.clear_bytes();
        r
    }

    fn make_correct(&self, report: &Report, cancel: &Cancel) -> Result<(), SetupError> {
        if !self.correct_missing() {
            return Ok(());
        }
        let dir = self.correct_dir();
        fs::create_dir_all(&dir).map_err(|e| SetupError::failed(format!("Could not make the folder {}: {e}", dir.display())))?;
        let missing: Vec<&PinFile> = self
            .pins
            .correct_files
            .iter()
            .filter(|f| !fs::metadata(dir.join(&f.name)).is_ok_and(|m| m.is_file() && m.len() == f.bytes))
            .collect();
        let total: u64 = missing.iter().map(|f| f.bytes).sum();
        if free_bytes(&self.cache) < total.saturating_add(DISK_MARGIN) {
            return Err(SetupError::failed(format!("Not enough disk space for the sentence-correction model ({} MB).", mb(total))));
        }
        let plan = self.plan(
            missing
                .iter()
                .map(|f| PlanFile {
                    url: self.hf_url(&self.pins.correct_repo, &self.pins.correct_revision, &f.from),
                    dest: dir.join(&f.name).to_string_lossy().into_owned(),
                    bytes: Some(f.bytes),
                    sha256: Some(f.sha256.clone()),
                    unpack: None,
                })
                .collect(),
        );
        let mut tally = Tally::new(0);
        run_child(&self.fetch, &plan, cancel, &mut |p| {
            if let Some((done, _)) = tally.update(p) {
                report(&if done >= total {
                    "Checking the sentence-correction model".to_string()
                } else {
                    format!("Downloading the sentence-correction model: {} of {} MB", mb(done), mb(total))
                });
            }
        })?;
        if self.correct_paths().is_some() {
            Ok(())
        } else {
            Err(SetupError::failed("The sentence-correction files are missing after the download"))
        }
    }

    /// The language model's GGUF file for a size.
    pub fn prepare_gguf(&self, q: Quant, report: impl Fn(&str) + Send + Sync + 'static, cancel: &Cancel) -> Result<(), SetupError> {
        let r = self.single(&format!("gguf-{}", q.as_str()), report, cancel, |r| self.make_gguf(q, r, cancel));
        self.clear_bytes();
        r
    }

    fn make_gguf(&self, q: Quant, report: &Report, cancel: &Cancel) -> Result<(), SetupError> {
        if self.gguf_path(q).is_some() {
            return Ok(());
        }
        if let Some(own) = &self.env.gguf {
            return Err(SetupError::failed(format!("GRAYLING_GGUF ({}) does not exist", own.display())));
        }
        let f = self.gguf_pin(q);
        let dir = self.gguf_dir();
        // A file at the place that no check has seen (one the person put there, or one from before the checks were remembered): taken when
        // its size and SHA-256 are right, and not used (it is made way for the download) when they are not.
        let there = dir.join(&f.name);
        if there.exists() {
            report("Checking the language model file");
            if is_file_of(&there, f, &self.verified) {
                return Ok(());
            }
            if cancel.is_cancelled() {
                return Err(SetupError::Stopped);
            }
            // Not ours to delete (someone may have put it there): out of the way as `<name>.wrong`, and the pinned file is downloaded.
            let mut aside = there.as_os_str().to_owned();
            aside.push(".wrong");
            let _ = fs::rename(&there, PathBuf::from(aside));
        }
        let mut sources = siblings(&self.cache, GGUF_PREFIX, Some(&dir));
        if let Some(h) = &self.hydor_cache {
            sources.extend(siblings(h, GGUF_PREFIX, None));
        }
        if !sources.is_empty() {
            report("Looking for the language model on this computer");
            if let Some(from) = same_file_in(&sources, f, cancel, &self.verified)
                && bring_in(&from, &dir.join(&f.name))
            {
                self.verified.remember(&dir.join(&f.name), &f.sha256);
                return Ok(());
            }
            if cancel.is_cancelled() {
                return Err(SetupError::Stopped);
            }
        }
        if free_bytes(&self.cache) < f.bytes.saturating_add(DISK_MARGIN) {
            return Err(SetupError::failed(format!("Not enough disk space for the language model ({} MB).", mb(f.bytes))));
        }
        let dest = dir.join(&f.name);
        let plan = self.plan(vec![PlanFile {
            url: self.hf_url(&self.pins.gguf_repo, &self.pins.gguf_revision, &f.from),
            dest: dest.to_string_lossy().into_owned(),
            bytes: Some(f.bytes),
            sha256: Some(f.sha256.clone()),
            unpack: None,
        }]);
        let mut tally = Tally::new(0);
        run_child(&self.fetch, &plan, cancel, &mut |p| {
            if let Some((done, _)) = tally.update(p) {
                self.note_bytes(Fetching::Llm, done.min(f.bytes), f.bytes);
                report(&if done >= f.bytes {
                    "Checking the language model".to_string()
                } else {
                    format!("Downloading the language model: {} of {} MB", mb(done), mb(f.bytes))
                });
            }
        })?;
        if dest.exists() {
            // (The download checked its size and SHA-256 before it took the name.)
            self.verified.remember(&dest, &f.sha256);
            Ok(())
        } else {
            Err(SetupError::failed("The language model is missing after the download"))
        }
    }

    /// llama.cpp's `llama-server` for this system, from the pinned release (not when `GRAYLING_LLAMA_SERVER` names one).
    pub fn prepare_llama(&self, report: impl Fn(&str) + Send + Sync + 'static, cancel: &Cancel) -> Result<(), SetupError> {
        let r = self.single("llama", report, cancel, |r| self.make_llama(r, cancel));
        self.clear_bytes();
        r
    }

    fn make_llama(&self, report: &Report, cancel: &Cancel) -> Result<(), SetupError> {
        if self.llama_binary().is_some() {
            return Ok(());
        }
        if let Some(own) = &self.env.llama_server {
            return Err(SetupError::failed(format!("GRAYLING_LLAMA_SERVER ({}) does not exist", own.display())));
        }
        if let Some(why) = self.llama_unavailable() {
            return Err(SetupError::Failed(why));
        }
        let folder = self.llama_folder();
        let exe = self.platform.exe("llama-server");
        // An earlier Hydor's copy of the same release.
        if let Some(h) = self.hydor_llama.as_ref().filter(|h| h.join(&exe).is_file()) {
            report("Taking llama.cpp from an earlier Hydor");
            let mut stage = folder.as_os_str().to_owned();
            stage.push(".partial");
            let stage = PathBuf::from(stage);
            let _ = fs::remove_dir_all(&stage);
            if copy_tree(h, &stage).and_then(|_| fs::remove_dir_all(&folder).or(Ok(()))).and_then(|_| fs::rename(&stage, &folder)).is_ok() {
                return Ok(());
            }
            let _ = fs::remove_dir_all(&stage);
        }
        let asset = &self.pins.llama_assets[&self.platform.key()];
        let url = format!("{}/{}/{}", self.pins.llama_url_base, self.pins.llama_tag, asset.name);
        self.fetch_program("llama.cpp", &url, asset, &folder, "llama-server", report, cancel)?;
        if self.llama_binary().is_some() { Ok(()) } else { Err(SetupError::failed("The llama.cpp download has no llama-server in it")) }
    }

    /// The pinned uv program (what makes the private Python).
    pub fn prepare_uv(&self, report: impl Fn(&str) + Send + Sync + 'static, cancel: &Cancel) -> Result<(), SetupError> {
        self.single("uv", report, cancel, |r| self.make_uv(r, cancel))
    }

    fn make_uv(&self, report: &Report, cancel: &Cancel) -> Result<(), SetupError> {
        if self.uv().is_some() {
            return Ok(());
        }
        let key = self.platform.key();
        let Some(asset) = self.pins.uv_assets.get(&key) else {
            return Err(SetupError::failed(format!("uv has no ready-made build for {} {}", self.platform.os, self.platform.arch)));
        };
        let url = format!("{}/{}/{}", self.pins.uv_url_base, self.pins.uv_version, asset.name);
        self.fetch_program("uv", &url, asset, &self.uv_folder(), "uv", report, cancel)?;
        if self.uv().is_some() { Ok(()) } else { Err(SetupError::failed("The uv download has no uv in it")) }
    }

    /// An archive of a program, downloaded, checked, unpacked so that the folder holding `find` is `folder`.
    #[allow(clippy::too_many_arguments)]
    fn fetch_program(
        &self,
        label: &str,
        url: &str,
        asset: &crate::pins::Archive,
        folder: &Path,
        find: &str,
        report: &Report,
        cancel: &Cancel,
    ) -> Result<(), SetupError> {
        let dir = self.downloads_dir();
        let dest = dir.join(&asset.name);
        if free_bytes(&self.data) < asset.bytes.saturating_add(DISK_MARGIN) {
            return Err(SetupError::failed(format!("Not enough disk space for {label} ({} MB).", mb(asset.bytes))));
        }
        let plan = self.plan(vec![PlanFile {
            url: url.to_string(),
            dest: dest.to_string_lossy().into_owned(),
            bytes: Some(asset.bytes),
            sha256: Some(asset.sha256.clone()),
            unpack: Some(Unpack { to: folder.to_string_lossy().into_owned(), strip: 0, find: find.to_string() }),
        }]);
        let mut tally = Tally::new(0);
        run_child(&self.fetch, &plan, cancel, &mut |p| {
            if let Progress::File { phase: Some(Phase::Unpack), .. } = p {
                report(&format!("Unpacking {label}"));
            } else if let Some((done, total)) = tally.update(p) {
                if label == "llama.cpp" {
                    self.note_bytes(Fetching::Llama, done.min(asset.bytes), asset.bytes);
                }
                report(&format!("Downloading {label}: {} of {} MB", mb(done), mb(if total == 0 { asset.bytes } else { total })));
            }
        })?;
        let _ = fs::remove_dir(&dir); // when nothing else is being downloaded
        Ok(())
    }
}

/// Adds up the bytes of the files of a plan as the child reports them.
struct Tally {
    base: u64,
    done: HashMap<String, (u64, u64)>,
}

impl Tally {
    fn new(base: u64) -> Tally {
        Tally { base, done: HashMap::new() }
    }
    /// A progress line of a file in transfer (not a phase's): all the bytes there are, and the file's total. None for other lines.
    fn update(&mut self, p: &Progress) -> Option<(u64, u64)> {
        let Progress::File { file, done, total, .. } = p else { return None };
        self.done.insert(file.clone(), (*done, *total));
        Some((self.base + self.done.values().map(|d| d.0).sum::<u64>(), *total))
    }
}
