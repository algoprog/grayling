//! Grayling for Python: the engine (`Engine`, in this process) and a client of the engine host (`Client`).
//!
//! A request goes in as a Python dict (or keyword arguments), is turned into the engine's JSON and back (`json` of Python's own, so
//! that there is nothing to keep in step), and the answer comes out as a dict with the same fields as the engine's JSON. Everything
//! that takes time lets go of the interpreter's lock first. There is no network code here: the downloads are in the Python layer.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use grayling::api::{Calibration, LoadOptions, Request, WordConf};
use grayling::llm::{LargeModel, LlamaClient};
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const VERSION: &str = env!("CARGO_PKG_VERSION");

// ---- errors (they are Python classes, in grayling/_errors.py) ----------------------------------------------------------------

fn raise(py: Python<'_>, class: &str, message: String, code: Option<String>) -> PyErr {
    let made = py.import("grayling._errors").and_then(|m| m.getattr(class)).and_then(|c| match &code {
        Some(code) => c.call1((message.as_str(), code.as_str())),
        None => c.call1((message.as_str(),)),
    });
    match made {
        Ok(e) => PyErr::from_value(e),
        Err(e) => e,
    }
}

fn engine_error(py: Python<'_>, e: grayling::Error, in_load: bool) -> PyErr {
    let class = match &e {
        grayling::Error::Request(_) => "RequestError",
        grayling::Error::Json(_) if !in_load => "RequestError",
        grayling::Error::Llm(_) | grayling::Error::LlmUnavailable(_) => "LlmError",
        _ if in_load => "ModelError",
        grayling::Error::Model(_) => "ModelError",
        _ => "GraylingError",
    };
    raise(py, class, e.to_string(), None)
}

fn client_error(py: Python<'_>, e: grayling_protocol::ClientError) -> PyErr {
    use grayling_protocol::ClientError as E;
    match &e {
        E::Remote(w) => raise(py, "HostError", w.message.clone(), Some(w.code.clone())),
        _ => raise(py, "HostUnavailable", e.to_string(), None),
    }
}

fn request_error(py: Python<'_>, message: impl Into<String>) -> PyErr {
    raise(py, "RequestError", message.into(), None)
}

// ---- Python <-> JSON ------------------------------------------------------------------------------------------------------------

fn to_json(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Value> {
    let text: String = py.import("json")?.call_method1("dumps", (obj,))?.extract()?;
    serde_json::from_str(&text).map_err(|e| request_error(py, e.to_string()))
}

fn from_json(py: Python<'_>, v: &Value) -> PyResult<Py<PyAny>> {
    Ok(py.import("json")?.call_method1("loads", (v.to_string(),))?.unbind())
}

/// The fields of a request (a dict and keyword arguments, the keywords winning); a field that is None is left out. Only the names in
/// `known` are taken, so that a misspelled `presicion` is told, not ignored.
fn fields_of(
    py: Python<'_>,
    request: Option<&Bound<'_, PyAny>>,
    fields: Option<&Bound<'_, PyDict>>,
    known: &[&str],
) -> PyResult<Map<String, Value>> {
    let mut out = Map::new();
    let mut take = |v: Value| -> PyResult<()> {
        let Value::Object(m) = v else { return Err(request_error(py, "a request is a dict (or keyword arguments)")) };
        for (k, v) in m {
            if !known.contains(&k.as_str()) {
                return Err(request_error(py, format!("{k}: not a field of a request (they are: {})", known.join(", "))));
            }
            if v.is_null() {
                out.remove(&k);
            } else {
                out.insert(k, v);
            }
        }
        Ok(())
    };
    if let Some(r) = request.filter(|r| !r.is_none()) {
        take(to_json(py, r)?)?;
    }
    if let Some(f) = fields {
        take(to_json(py, f.as_any())?)?;
    }
    Ok(out)
}

/// The fields of a `correct` request.
const CORRECT_FIELDS: &[&str] = &["text", "before", "mode", "lang", "tab"];

const REQUEST_FIELDS: &[&str] = &[
    "surface",
    "text",
    "reply",
    "prev",
    "doc",
    "session",
    "after",
    "apart",
    "want",
    "fix",
    "precision",
    "next",
    "cache",
    "switch",
    "typed_words",
    "context_words",
    "theta",
    "words",
    "tab",
];

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// ---- the thresholds of the pinned release --------------------------------------------------------------------------------------

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether the folder is the pinned release (its calibration.json is the pinned file): then the thresholds measured for it are used.
fn is_pinned(dir: &Path) -> bool {
    let Some(pin) = grayling_pins::SMALL_MODEL_FILES.iter().find(|f| f.name == "calibration.json") else { return false };
    std::fs::read(dir.join("calibration.json")).is_ok_and(|b| b.len() as u64 == pin.bytes && hex(&Sha256::digest(&b)) == pin.sha256)
}

// ---- the engine ------------------------------------------------------------------------------------------------------------------

/// The engine, loaded from a release folder. It answers one request at a time (a second thread waits its turn), and lets go of the
/// interpreter's lock while it works.
#[pyclass(module = "grayling")]
struct Engine {
    inner: Mutex<grayling::Engine>,
    loaded: Value,
    pinned: bool,
}

fn llm_from(url: Option<&str>) -> Result<Option<Box<dyn LargeModel>>, grayling::Error> {
    match url {
        None => Ok(None),
        Some(u) => Ok(Some(Box::new(LlamaClient::new(u, 1000, grayling::llm::TIMEOUT)?))),
    }
}

#[pymethods]
impl Engine {
    /// Loads the release folder `path` (the small model: `grayling.download()` makes one), and with `personal` the personal model
    /// beside it. `llm_url` is the address of llama.cpp's llama-server with Qwen3.5-0.8B-Base (none: the small model alone).
    ///
    /// On the pinned release the thresholds are the ones measured for it. For another folder `word_conf="marg"` has no thresholds of
    /// its own: give `calibration_marg` (plan -> precision -> threshold), or use `word_conf="greedy"`.
    ///
    /// `words` is a word list file (`training/scripts/build_wordlist.py` makes one): a request with `words={"min_prefix": 2, "m": 20,
    /// "lam": 1.0}` then chooses the word among the listed words that begin with the letters typed, by what the models say of each
    /// and how common each is. Without the file, or without `words` in the request, the models alone choose.
    #[staticmethod]
    #[pyo3(signature = (path, personal=None, llm_url=None, threads=0, fix=true, word_conf="marg", *, calibration=None, calibration_marg=None, words=None))]
    #[allow(clippy::too_many_arguments)]
    fn load(
        py: Python<'_>,
        path: PathBuf,
        personal: Option<PathBuf>,
        llm_url: Option<String>,
        threads: usize,
        fix: bool,
        word_conf: &str,
        calibration: Option<&Bound<'_, PyAny>>,
        calibration_marg: Option<&Bound<'_, PyAny>>,
        words: Option<PathBuf>,
    ) -> PyResult<Engine> {
        let word_conf = match word_conf {
            "marg" => WordConf::Marg,
            "greedy" => WordConf::Greedy,
            other => return Err(request_error(py, format!("word_conf: \"marg\" or \"greedy\", not {other:?}"))),
        };
        let own = |o: Option<&Bound<'_, PyAny>>| -> PyResult<Option<Calibration>> {
            match o.filter(|o| !o.is_none()) {
                None => Ok(None),
                Some(o) => serde_json::from_value(to_json(py, o)?)
                    .map(Some)
                    .map_err(|e| request_error(py, format!("a table of thresholds is plan -> precision -> number: {e}"))),
            }
        };
        let (calibration, calibration_marg) = (own(calibration)?, own(calibration_marg)?);
        let options = LoadOptions { fix, threads, word_conf, ..LoadOptions::default() };
        let done = py.detach(move || -> Result<(grayling::Engine, grayling::api::Loaded, bool), grayling::Error> {
            let pinned = is_pinned(&path);
            let (cal, marg) = if pinned && calibration.is_none() && calibration_marg.is_none() {
                (Some(grayling_pins::calibration()), Some(grayling_pins::calibration_marg()))
            } else {
                (calibration, calibration_marg)
            };
            let mut engine = grayling::Engine::new();
            let llm = llm_from(llm_url.as_deref())?;
            let loaded = engine.load(&path, personal.as_deref(), llm, &options, cal.as_ref(), marg.as_ref())?;
            engine.load_word_list(words.as_deref())?;
            Ok((engine, loaded, pinned))
        });
        let (engine, loaded, pinned) = done.map_err(|e| engine_error(py, e, true))?;
        let loaded = serde_json::to_value(loaded).map_err(|e| request_error(py, e.to_string()))?;
        Ok(Engine { inner: Mutex::new(engine), loaded, pinned })
    }

    /// The suggestion for a request: a dict (`{"surface": "text", "text": "…", "precision": 0.3}`) or keyword arguments
    /// (`suggest(text="…", fix=True)`), and a dict of the engine's JSON comes back: `word`, `next`, `conf`, `theta`, `show`, `fix`…
    #[pyo3(signature = (request=None, /, **fields))]
    fn suggest(&self, py: Python<'_>, request: Option<&Bound<'_, PyAny>>, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
        let m = fields_of(py, request, fields, REQUEST_FIELDS)?;
        let req: Request = serde_json::from_value(Value::Object(m)).map_err(|e| request_error(py, e.to_string()))?;
        let answer = py.detach(|| lock(&self.inner).suggest(&req, None)).map_err(|e| engine_error(py, e, false))?;
        from_json(py, &serde_json::to_value(answer).map_err(|e| request_error(py, e.to_string()))?)
    }

    /// The earlier texts of a chat (`own[i]`: whether the person wrote `texts[i]`), for the requests that name this `session`.
    #[pyo3(signature = (session, texts, own=None))]
    fn session(&self, py: Python<'_>, session: &str, texts: Vec<String>, own: Option<Vec<bool>>) {
        py.detach(|| lock(&self.inner).session(session, &texts, own.as_deref()));
    }

    /// Forgets the rows kept for the next request of the same context (for measurements): the next request makes them again.
    fn forget_rows(&self, py: Python<'_>) {
        py.detach(|| lock(&self.inner).forget_rows());
    }

    /// The token ids of a text (Qwen's tokenizer, as the language model sees it).
    fn encode(&self, py: Python<'_>, text: &str) -> PyResult<Vec<u32>> {
        py.detach(|| lock(&self.inner).encode(text)).map_err(|e| engine_error(py, e, false))
    }

    /// How many milliseconds the last 500 requests took, at a quantile (0.5: the median); None before the first.
    fn percentile(&self, q: f64) -> Option<f64> {
        lock(&self.inner).percentile(q)
    }

    /// For tests only: the word fixer with another list of misspellings (misspellings.json's form), such as the one golden answers
    /// were made with.
    fn _use_misspellings(&self, py: Python<'_>, listed: &str) -> PyResult<()> {
        let scorer = grayling::fixes::Scorer::bundled_with(listed).map_err(|e| engine_error(py, e, true))?;
        lock(&self.inner).set_scorer(scorer);
        Ok(())
    }

    /// Changes the language model (the address of a llama-server, or None for none).
    #[pyo3(signature = (url=None))]
    fn set_llm(&self, py: Python<'_>, url: Option<String>) -> PyResult<()> {
        let llm = llm_from(url.as_deref()).map_err(|e| engine_error(py, e, true))?;
        lock(&self.inner).set_llm(llm);
        Ok(())
    }

    /// What the load said: `{"model": "base" | "personal", "languages": {…}, "personal_error"?: "…"}`.
    #[getter]
    fn loaded(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        from_json(py, &self.loaded)
    }

    /// The small model that answers: "base" or "personal".
    #[getter]
    fn model(&self) -> String {
        self.loaded["model"].as_str().unwrap_or("base").to_string()
    }

    /// Whether the folder was the pinned release (its thresholds are then the ones measured for it).
    #[getter]
    fn pinned(&self) -> bool {
        self.pinned
    }

    /// How many requests were answered.
    #[getter]
    fn requests(&self) -> u64 {
        lock(&self.inner).requests()
    }

    /// Why the language model gave no answer last time, if it did not.
    #[getter]
    fn llm_error(&self) -> Option<String> {
        lock(&self.inner).llm_error().map(str::to_string)
    }

    /// The thresholds in use: plan -> precision -> the confidence it needs.
    #[getter]
    fn calibration(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        from_json(py, &serde_json::to_value(lock(&self.inner).calibration()).unwrap_or_default())
    }

    fn __repr__(&self) -> String {
        format!("<grayling.Engine model={} requests={}>", self.model(), self.requests())
    }
}

// ---- the engine host's client --------------------------------------------------------------------------------------------------

fn exe_name() -> &'static str {
    if cfg!(windows) { "grayling.exe" } else { "grayling" }
}

fn runnable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

/// The `grayling` program: `program`, `$GRAYLING_BIN`, `<data>/bin/<version>/` (where the Node package puts the one it downloads), the
/// PATH. None when there is none.
fn find_program_in(program: Option<&Path>, paths: Option<&grayling_protocol::Paths>) -> Option<PathBuf> {
    let env_bin = std::env::var_os("GRAYLING_BIN").filter(|v| !v.is_empty()).map(PathBuf::from);
    for p in [program.map(Path::to_path_buf), env_bin].into_iter().flatten() {
        if runnable(&p) {
            return Some(p);
        }
    }
    if let Some(p) = paths.cloned().or_else(|| grayling_protocol::Paths::resolve().ok()) {
        let f = p.data.join("bin").join(VERSION).join(exe_name());
        if runnable(&f) {
            return Some(f);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(exe_name())).find(|f| runnable(f))
}

/// The version a program says it is (`grayling version`), within 10 s.
fn program_version(program: &Path) -> Option<String> {
    use std::io::Read;
    let mut child = std::process::Command::new(program)
        .arg("version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let end = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    let mut words = out.split_whitespace();
    (words.next()? == "grayling").then(|| words.next().map(str::to_string)).flatten()
}

/// The engine host of this computer: the one engine that every program that uses Grayling shares (docs/protocol.md). It answers
/// with the same JSON as `Engine`, from whatever thread asks, and can start the host (the `grayling` program) when it is not running.
#[pyclass(module = "grayling")]
struct Client {
    live: std::sync::Arc<grayling_protocol::Kept>,
}

/// (The connection is `grayling_protocol::Kept`: it connects again by itself when the host goes.)
fn answer(py: Python<'_>, mut v: Value) -> PyResult<Py<PyAny>> {
    if let Value::Object(m) = &mut v {
        m.remove("id");
    }
    from_json(py, &v)
}

impl Client {
    fn call(&self, py: Python<'_>, op: &str, fields: Value) -> PyResult<Value> {
        py.detach(|| self.live.request(op, fields)).map_err(|e| client_error(py, e))
    }
}

#[pymethods]
impl Client {
    /// Connects to the engine host. With `start` (the default) it starts the host when none runs, with the `grayling` program found
    /// as `find_program()` says (or `program`), and hands an older host over to that program's version; with `start=False` it only
    /// connects to the one that runs. `client` names this program to the host (letters, digits, `.`, `_`, `-`); `home` is another
    /// data folder than the person's own (the host of that folder).
    #[staticmethod]
    #[pyo3(signature = (start=true, *, program=None, client="python", instance="", home=None, start_timeout=15.0, request_timeout=30.0))]
    #[allow(clippy::too_many_arguments)]
    fn connect(
        py: Python<'_>,
        start: bool,
        program: Option<PathBuf>,
        client: &str,
        instance: &str,
        home: Option<PathBuf>,
        start_timeout: f64,
        request_timeout: f64,
    ) -> PyResult<Client> {
        let paths = match &home {
            Some(h) => Some(grayling_protocol::Paths::for_home(h).map_err(|e| raise(py, "HostUnavailable", e.to_string(), None))?),
            None => None,
        };
        let secs = |name: &str, v: f64| -> PyResult<Duration> {
            if v.is_finite() && v > 0.0 {
                Ok(Duration::from_secs_f64(v.min(86_400.0)))
            } else {
                Err(PyTypeError::new_err(format!("{name}: a number of seconds above 0")))
            }
        };
        let mut opts = grayling_protocol::Options::new(client, VERSION);
        opts.instance = instance.to_string();
        opts.paths = paths.clone();
        opts.start_timeout = secs("start_timeout", start_timeout)?;
        opts.request_timeout = secs("request_timeout", request_timeout)?;
        let hello_check = grayling_protocol::Hello {
            protocol: grayling_protocol::PROTOCOL,
            client: client.to_string(),
            instance: instance.to_string(),
            version: VERSION.to_string(),
            engine: VERSION.to_string(),
        };
        hello_check.check().map_err(PyTypeError::new_err)?;
        let made = py.detach(move || {
            if start {
                opts.program = find_program_in(program.as_deref(), paths.as_ref());
                if let Some(p) = &opts.program {
                    opts.engine = program_version(p).unwrap_or_else(|| VERSION.to_string());
                }
                let no_program = opts.program.is_none();
                grayling_protocol::Client::connect_or_start(&opts, |_| {}).map_err(|e| (e, no_program))
            } else {
                grayling_protocol::Client::connect(&opts, |_| {}).map_err(|e| (e, false))
            }
        });
        match made {
            Ok(inner) => Ok(Client { live: grayling_protocol::Kept::new(inner) }),
            Err((e, no_program)) => {
                let hint = if no_program {
                    " (no `grayling` program was found to start it: install it, or put its path in GRAYLING_BIN)"
                } else {
                    ""
                };
                match &e {
                    grayling_protocol::ClientError::Remote(_) => Err(client_error(py, e)),
                    _ => Err(raise(py, "HostUnavailable", format!("{e}{hint}"), None)),
                }
            }
        }
    }

    /// A suggestion, as `Engine.suggest` gives it, with the host's own `theta` for this client; None when there is none to give
    /// (the host is starting, or off, or a newer request of the same `tab` dropped this one): `suggest_raw` says why.
    #[pyo3(signature = (request=None, /, **fields))]
    fn suggest(&self, py: Python<'_>, request: Option<&Bound<'_, PyAny>>, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
        let v = self.suggest_value(py, request, fields)?;
        if v.get("none").is_some() {
            return Ok(py.None());
        }
        answer(py, v)
    }

    /// `suggest`, with what the host said as it is: an answer, or `{"none": "starting" | "dropped" | "memory" | "failed" | "off" |
    /// "elsewhere"}`.
    #[pyo3(signature = (request=None, /, **fields))]
    fn suggest_raw(&self, py: Python<'_>, request: Option<&Bound<'_, PyAny>>, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
        let v = self.suggest_value(py, request, fields)?;
        answer(py, v)
    }

    /// Whole-sentence correction (a preview): the sentence the person has just finished, fixed (`mode="fix"`: each change shown only when the
    /// model is sure of it) or improved (`mode="improve"`): `{"text": "I went to the store.", "edits": [{"start": 0, "end": 1,
    /// "replacement": "I", "kind": "case"}], "ms": {…}}`, the edits for the text asked about (offsets in characters). None when there is
    /// none to give: `correct_raw` says why.
    #[pyo3(signature = (request=None, /, **fields))]
    fn correct(&self, py: Python<'_>, request: Option<&Bound<'_, PyAny>>, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
        let v = self.correct_value(py, request, fields)?;
        if v.get("none").is_some() {
            return Ok(py.None());
        }
        answer(py, v)
    }

    /// `correct`, with what the host said as it is: a correction, or `{"none": "off" | "no language model" | "nothing to fix" | "busy" |
    /// "starting" | "dropped" | "memory" | "failed"}`.
    #[pyo3(signature = (request=None, /, **fields))]
    fn correct_raw(&self, py: Python<'_>, request: Option<&Bound<'_, PyAny>>, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
        let v = self.correct_value(py, request, fields)?;
        answer(py, v)
    }

    /// Makes ready what a suggestion needs (the first call ever starts the set-up: about 1.1 GB of downloads); the state.
    fn warm(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let v = self.call(py, "warm", Value::Null)?;
        answer(py, v)
    }

    /// Try again now, after a failed download or a language model that did not start: the host forgets the failures it was waiting out
    /// and starts again at once (a download goes on from what is there); the state.
    fn retry(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let v = self.call(py, "retry", Value::Null)?;
        answer(py, v)
    }

    /// The settings and the status: `{"settings": {…}, "status": {"state": "ready", …}}`.
    fn state(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let v = self.call(py, "state", Value::Null)?;
        answer(py, v)
    }

    /// Changes settings (a dict, or keyword arguments: `set(llm="off", threads=2)`); the state. They are shared by every client.
    #[pyo3(signature = (settings=None, /, **fields))]
    fn set(&self, py: Python<'_>, settings: Option<&Bound<'_, PyAny>>, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
        let mut m = Map::new();
        for src in [settings, fields.map(|f| f.as_any())].into_iter().flatten().filter(|s| !s.is_none()) {
            match to_json(py, src)? {
                Value::Object(o) => m.extend(o),
                _ => return Err(request_error(py, "settings are a dict (or keyword arguments)")),
            }
        }
        let v = self.call(py, "set", json!({ "settings": m }))?;
        answer(py, v)
    }

    /// The earlier texts of a chat, for the requests that name this `session`.
    #[pyo3(signature = (session, texts, own=None))]
    fn session(&self, py: Python<'_>, session: &str, texts: Vec<String>, own: Option<Vec<bool>>) -> PyResult<()> {
        let mut f = json!({ "session": session, "texts": texts });
        if let Some(own) = own {
            f["own"] = json!(own);
        }
        self.call(py, "session", f).map(drop)
    }

    /// Adds counts of what suggestions did (never any text): `usage({"shown": 3, "taken": 1})`; this client's usage and thresholds.
    #[pyo3(signature = (counts, judged=None))]
    fn usage(&self, py: Python<'_>, counts: &Bound<'_, PyAny>, judged: Option<&Bound<'_, PyAny>>) -> PyResult<Py<PyAny>> {
        let mut f = json!({ "counts": to_json(py, counts)? });
        if let Some(j) = judged.filter(|j| !j.is_none()) {
            f["judged"] = to_json(py, j)?;
        }
        let v = self.call(py, "usage", f)?;
        answer(py, v)
    }

    /// A word that is never offered as a typo again (to any client); how many words are kept.
    fn keep(&self, py: Python<'_>, word: &str) -> PyResult<u64> {
        let v = self.call(py, "keep", json!({ "word": word }))?;
        Ok(v.get("kept").and_then(Value::as_u64).unwrap_or(0))
    }

    /// What the host is: its pid, version, data and cache folders, clients and log.
    fn info(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let v = self.call(py, "info", Value::Null)?;
        answer(py, v)
    }

    /// Asks the host to end (a client that still wants it starts it again).
    fn stop(&self, py: Python<'_>) -> PyResult<()> {
        self.call(py, "stop", Value::Null).map(drop)
    }

    /// Any request of docs/protocol.md: `request("learn", action="pause")`; the answer without its `id`.
    #[pyo3(signature = (op, fields=None, /, **kwargs))]
    fn request(
        &self,
        py: Python<'_>,
        op: &str,
        fields: Option<&Bound<'_, PyAny>>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let mut m = Map::new();
        for src in [fields, kwargs.map(|f| f.as_any())].into_iter().flatten().filter(|s| !s.is_none()) {
            match to_json(py, src)? {
                Value::Object(o) => m.extend(o),
                _ => return Err(request_error(py, "the fields of a request are a dict (or keyword arguments)")),
            }
        }
        m.remove("id");
        m.remove("op");
        let v = self.call(py, op, Value::Object(m))?;
        answer(py, v)
    }

    /// What the host said in hello: `{"protocol": 1, "engine": "0.1.0", "pid": 4711}`.
    #[getter]
    fn host(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let c = self.live.current();
        let h = c.host();
        from_json(py, &json!({ "protocol": h.protocol, "engine": h.engine, "pid": h.pid }))
    }

    /// Whether the connection has ended.
    #[getter]
    fn closed(&self) -> bool {
        self.live.current().is_closed()
    }

    /// Ends the connection for good (the host goes on, and is not connected to again).
    fn close(&self) {
        self.live.close();
    }

    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    #[pyo3(signature = (*_exc))]
    fn __exit__(&self, _exc: &Bound<'_, pyo3::types::PyTuple>) -> bool {
        self.close();
        false
    }

    fn __repr__(&self) -> String {
        let c = self.live.current();
        let h = c.host();
        format!("<grayling.Client host pid {} engine {}{}>", h.pid, h.engine, if c.is_closed() { " closed" } else { "" })
    }
}

impl Client {
    fn correct_value(&self, py: Python<'_>, request: Option<&Bound<'_, PyAny>>, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Value> {
        let m = fields_of(py, request, fields, CORRECT_FIELDS)?;
        self.call(py, "correct", Value::Object(m))
    }

    fn suggest_value(&self, py: Python<'_>, request: Option<&Bound<'_, PyAny>>, fields: Option<&Bound<'_, PyDict>>) -> PyResult<Value> {
        let m = fields_of(py, request, fields, REQUEST_FIELDS)?;
        self.call(py, "suggest", Value::Object(m))
    }
}

// ---- what is pinned, and where things are -----------------------------------------------------------------------------------------

fn pin_file(f: &grayling_pins::PinnedFile) -> Value {
    json!({ "from": f.from, "name": f.name, "bytes": f.bytes, "sha256": f.sha256 })
}

/// What is downloaded, pinned: the small model's repository, revision and files (size and SHA-256 of each), the language model's
/// GGUF files, the folder names of the cache, and the thresholds. The Python layer reads them from here, never from a copy.
#[pyfunction]
fn pins(py: Python<'_>) -> PyResult<Py<PyAny>> {
    use grayling_pins as p;
    let v = json!({
        "small": {
            "repo": p::SMALL_MODEL_REPO,
            "revision": p::SMALL_MODEL_REVISION,
            "files": p::SMALL_MODEL_FILES.iter().map(pin_file).collect::<Vec<_>>(),
            "needs": p::SMALL_MODEL_NEEDS,
            "folder": p::folder_name(p::RELEASE_PREFIX, p::SMALL_MODEL_REVISION),
        },
        "gguf": {
            "repo": p::GGUF_REPO,
            "revision": p::GGUF_REVISION,
            "q8": pin_file(&p::GGUF_Q8),
            "q4": pin_file(&p::GGUF_Q4),
            "folder": p::folder_name(p::GGUF_PREFIX, p::GGUF_REVISION),
        },
        "calibration": p::calibration(),
        "calibration_marg": p::calibration_marg(),
    });
    from_json(py, &v)
}

/// Where Grayling keeps things on this computer, by the same rules as the engine host: `data`, `cache` (the models) and `socket`.
#[pyfunction]
fn paths(py: Python<'_>) -> PyResult<Py<PyAny>> {
    let p = grayling_protocol::Paths::resolve().map_err(|e| raise(py, "GraylingError", e.to_string(), None))?;
    from_json(py, &json!({ "data": p.data, "cache": p.cache, "socket": p.socket.display() }))
}

/// The `grayling` program that a `Client` would start, or None.
#[pyfunction]
#[pyo3(signature = (program=None))]
fn find_program(program: Option<PathBuf>) -> Option<PathBuf> {
    find_program_in(program.as_deref(), None)
}

#[pymodule]
fn _grayling(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", VERSION)?;
    m.add_class::<Engine>()?;
    m.add_class::<Client>()?;
    m.add_function(wrap_pyfunction!(pins, m)?)?;
    m.add_function(wrap_pyfunction!(paths, m)?)?;
    m.add_function(wrap_pyfunction!(find_program, m)?)?;
    Ok(())
}
