//! `grayling http`: a small HTTP/1.1 server on 127.0.0.1 for programs in other languages (docs/http-api.md). It is a client of the engine
//! host like any other (the client name is `http`): it connects when a request comes and lets go when none has for a minute, so that it
//! does not keep the host alive.
//!
//! What it guards against: the Host header must be `127.0.0.1` or `localhost` with this port (a web page reaching the port by a name
//! of its own, DNS rebinding, is refused); a request that carries an `Origin` header is refused unless `--origin` allowed that origin;
//! and every route but the description needs the token (`Authorization: Bearer <token>`, kept in `<data>/http-token`, 0600), unless
//! `--no-token`. There is no CORS without `--origin`.
//!
//! Written on tokio with a hand-made request parser: it takes what a client library sends (a request line, headers, a body with a
//! `Content-Length`), keep-alive, and nothing else (no chunked bodies, no upgrades).

use std::io::Write as _;
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use grayling_protocol::client::{Client, ClientError, Options};
use grayling_protocol::messages::*;
use grayling_protocol::paths::Paths;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::version;

pub const DEFAULT_PORT: u16 = 4774;
const HEAD_MAX: usize = 16 * 1024;
const BODY_MAX: usize = 4 * 1024 * 1024;
/// The host connection is let go of after this long without a request.
const LINK_IDLE: Duration = Duration::from_secs(60);
const KEEP_ALIVE_IDLE: Duration = Duration::from_secs(30);

pub struct Config {
    pub port: u16,
    /// None: no token (`--no-token`).
    pub token: Option<String>,
    /// The one origin a web page may read the answers from (CORS).
    pub origin: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Req {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone)]
pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Resp {
    fn json(status: u16, v: &Value) -> Resp {
        Resp { status, headers: vec![("Content-Type".into(), "application/json".into())], body: serde_json::to_vec(v).unwrap_or_default() }
    }
    fn error(status: u16, code: &str, message: impl Into<String>) -> Resp {
        Resp::json(status, &json!({ "error": { "code": code, "message": message.into() } }))
    }
    fn empty(status: u16) -> Resp {
        Resp { status, headers: Vec::new(), body: Vec::new() }
    }
    fn with(mut self, k: &str, v: impl Into<String>) -> Resp {
        self.headers.push((k.to_string(), v.into()));
        self
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

fn eq_constant_time(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

/// The state of the server: its settings, and the connection to the engine host.
pub struct Http {
    cfg: Config,
    link: Mutex<Option<(Arc<Client>, Instant)>>,
    busy: AtomicUsize,
    options: Options,
}

impl Http {
    pub fn new(cfg: Config) -> Arc<Http> {
        let mut options = Options::new("http", &version());
        options.program = std::env::current_exe().ok();
        options.engine = version();
        Http::with_options(cfg, options)
    }

    /// With the options of the connection chosen (tests give the paths of a host of their own).
    pub fn with_options(cfg: Config, options: Options) -> Arc<Http> {
        Arc::new(Http { cfg, link: Mutex::new(None), busy: AtomicUsize::new(0), options })
    }

    /// The connection to the host: made (starting the host when it is not running) or the one that is there. Blocks.
    fn client(&self) -> Result<Arc<Client>, ClientError> {
        let mut g = self.link.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((c, at)) = g.as_mut()
            && !c.is_closed()
        {
            *at = Instant::now();
            return Ok(c.clone());
        }
        let c = Arc::new(Client::connect_or_start(&self.options, |_| {})?);
        *g = Some((c.clone(), Instant::now()));
        Ok(c)
    }

    /// Lets go of the host when nothing has asked for a while (so that the host may end when idle).
    fn let_go_when_idle(&self) {
        let mut g = self.link.lock().unwrap_or_else(|e| e.into_inner());
        if self.busy.load(Ordering::SeqCst) == 0
            && let Some((c, at)) = g.as_ref()
            && (c.is_closed() || at.elapsed() >= LINK_IDLE)
        {
            c.close();
            *g = None;
        }
    }

    // ---- the checks every request goes through -------------------------------------------------------------------------------

    /// What a request is refused with before anything is looked at, or answered with without the host (a preflight).
    pub fn pre(&self, r: &Req) -> Option<Resp> {
        // DNS rebinding: a name that is not ours for this port.
        let host = r.header("host").unwrap_or("").to_ascii_lowercase();
        let ok = [format!("127.0.0.1:{}", self.cfg.port), format!("localhost:{}", self.cfg.port)].contains(&host)
            || (self.cfg.port == 80 && matches!(host.as_str(), "127.0.0.1" | "localhost"));
        if !ok {
            return Some(Resp::error(403, "host", "the Host header must be 127.0.0.1 or localhost with this server's port"));
        }
        // A web page: allowed only from the origin that was named.
        let origin = r.header("origin");
        let cors = match (origin, &self.cfg.origin) {
            (None, _) => None,
            (Some(o), Some(allowed)) if o == allowed => Some(o.to_string()),
            (Some(_), _) => {
                return Some(Resp::error(403, "origin", "a web page may use this server only from the origin given with --origin"));
            }
        };
        if r.method == "OPTIONS" {
            return Some(match cors {
                Some(o) => cors_headers(Resp::empty(204), &o)
                    .with("Access-Control-Allow-Methods", "GET, POST, PUT, OPTIONS")
                    .with("Access-Control-Allow-Headers", "Authorization, Content-Type")
                    .with("Access-Control-Max-Age", "600"),
                None => Resp::error(405, "method", "OPTIONS is for web pages of the origin given with --origin"),
            });
        }
        if r.path != "/v1/openapi.json"
            && let Some(token) = &self.cfg.token
        {
            let given =
                r.header("authorization").and_then(|a| a.strip_prefix("Bearer ").or_else(|| a.strip_prefix("bearer "))).unwrap_or("");
            if !eq_constant_time(given.trim(), token) {
                return Some(
                    Resp::error(401, "token", "send the token as `Authorization: Bearer <token>` (it is in the data folder's http-token)")
                        .with("WWW-Authenticate", "Bearer"),
                );
            }
        }
        None
    }

    /// The CORS headers of an answer to a request from the allowed origin.
    pub fn cors(&self, r: &Req, resp: Resp) -> Resp {
        match (r.header("origin"), &self.cfg.origin) {
            (Some(o), Some(a)) if o == a => cors_headers(resp, o),
            _ => resp,
        }
    }

    // ---- the routes ----------------------------------------------------------------------------------------------------------

    /// The suggestion a request asks for, checked.
    pub fn suggest_request(r: &Req) -> Result<SuggestRequest, Resp> {
        if r.method != "POST" {
            return Err(Resp::error(405, "method", "POST the request to /v1/suggest").with("Allow", "POST"));
        }
        let bad = |e: serde_json::Error| Resp::error(400, "bad", format!("the request is not one: {e}"));
        let mut v: Value = serde_json::from_slice(&r.body).map_err(bad)?;
        // A word typed wrong is looked for unless the request says not to: a page's text box (`grayling/web`) has that for a switch of its own.
        if let Value::Object(m) = &mut v {
            m.entry("fix").or_insert(Value::Bool(true));
        }
        serde_json::from_value::<SuggestRequest>(v).map_err(bad)
    }

    pub fn suggestion(result: Result<Suggestion, ClientError>) -> Resp {
        match result {
            Ok(Suggestion::Answer(a)) => Resp::json(200, &serde_json::to_value(&*a).unwrap_or_default()),
            Ok(Suggestion::None(why)) => Resp::empty(204).with("Grayling-None", why),
            Err(e) => error_of(e),
        }
    }

    /// The correction a request asks for, checked (`POST /v1/correct`: the fields of `CorrectRequest`, docs/protocol.md).
    pub fn correct_request(r: &Req) -> Result<CorrectRequest, Resp> {
        if r.method != "POST" {
            return Err(Resp::error(405, "method", "POST the request to /v1/correct").with("Allow", "POST"));
        }
        let bad = |e: serde_json::Error| Resp::error(400, "bad", format!("the request is not one: {e}"));
        let c: CorrectRequest = serde_json::from_slice(&r.body).map_err(bad)?;
        if c.text.chars().count() > CORRECT_MAX_CHARS {
            return Err(Resp::error(400, "bad", format!("text is at most {CORRECT_MAX_CHARS} characters")));
        }
        Ok(c)
    }

    pub fn correction(result: Result<Corrected, ClientError>) -> Resp {
        match result {
            Ok(Corrected::Correction(c)) => Resp::json(200, &serde_json::to_value(&*c).unwrap_or_default()),
            Ok(Corrected::None(why)) => Resp::empty(204).with("Grayling-None", why),
            Err(e) => error_of(e),
        }
    }

    /// Every route but the suggestion (which waits, and is cancelled when the connection closes): blocks while the host answers.
    pub fn handle(&self, r: &Req) -> Resp {
        let path = r.path.split('?').next().unwrap_or("");
        let (method, body) = (r.method.as_str(), &r.body);
        let wrong = |allowed: &str| Resp::error(405, "method", format!("this is a {allowed} route")).with("Allow", allowed);
        let json_body = || -> Result<Value, Resp> {
            if body.is_empty() {
                return Ok(Value::Object(Default::default()));
            }
            serde_json::from_slice::<Value>(body).map_err(|e| Resp::error(400, "bad", format!("the body is not JSON: {e}")))
        };
        if path == "/v1/openapi.json" {
            return if method == "GET" { Resp::json(200, &openapi(self.cfg.port)) } else { wrong("GET") };
        }
        let c = match path {
            "/v1/state" | "/v1/warm" | "/v1/retry" | "/v1/settings" | "/v1/usage" | "/v1/keep" | "/v1/session" => match self.client() {
                Ok(c) => c,
                Err(e) => return error_of(e),
            },
            _ => return Resp::error(404, "route", format!("no route {path}")),
        };
        let answer = |r: Result<Value, ClientError>| match r {
            Ok(v) => Resp::json(200, &v),
            Err(e) => error_of(e),
        };
        match (path, method) {
            ("/v1/state", "GET") => answer(c.request("state", Value::Null)),
            ("/v1/warm", "POST") => answer(c.request("warm", Value::Null)),
            ("/v1/retry", "POST") => answer(c.request("retry", Value::Null)),
            ("/v1/settings", "PUT") => match json_body() {
                // `{"settings": {...}}` is taken as the settings too.
                Ok(Value::Object(m)) if m.len() == 1 && m.get("settings").is_some_and(Value::is_object) => {
                    answer(c.request("set", Value::Object(m)))
                }
                Ok(v @ Value::Object(_)) => answer(c.request("set", json!({ "settings": v }))),
                Ok(_) => Resp::error(400, "bad", "send the settings to change as an object"),
                Err(e) => e,
            },
            ("/v1/usage", "POST") => match json_body() {
                Ok(v) => answer(c.request("usage", v)),
                Err(e) => e,
            },
            ("/v1/keep", "POST") => match json_body() {
                Ok(v) => answer(c.request("keep", v)),
                Err(e) => e,
            },
            ("/v1/session", "POST") => match json_body() {
                Ok(v) => answer(c.request("session", v)),
                Err(e) => e,
            },
            ("/v1/state", _) => wrong("GET"),
            ("/v1/settings", _) => wrong("PUT"),
            _ => wrong("POST"),
        }
    }
}

/// (Once: a browser refuses an answer that says it twice, and a preflight's answer has it already when it gets to [`Http::cors`].)
fn cors_headers(r: Resp, origin: &str) -> Resp {
    if r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Access-Control-Allow-Origin")) {
        return r;
    }
    r.with("Access-Control-Allow-Origin", origin).with("Vary", "Origin")
}

/// The status an error of the host's connection comes to, with the host's own words.
fn error_of(e: ClientError) -> Resp {
    match &e {
        ClientError::Remote(w) => {
            let status = match w.code.as_str() {
                "bad" => 400,
                "op" => 404,
                "cannot" => 409,
                "busy" | "replaced" | "failed" => 503,
                _ => 502,
            };
            Resp::error(status, &w.code, w.message.clone())
        }
        ClientError::Timeout => Resp::error(503, "timeout", e.to_string()),
        ClientError::Protocol(_) => Resp::error(502, "protocol", e.to_string()),
        _ => Resp::error(503, "host", e.to_string()),
    }
}

// ---- the wire -----------------------------------------------------------------------------------------------------------------

/// Reads the head of a request (up to the empty line) and its body. Err carries the answer to give (and then close).
async fn read_request<R: AsyncBufReadExt + AsyncReadExt + Unpin>(r: &mut R, first: bool) -> Result<Option<Req>, Resp> {
    let mut head: Vec<u8> = Vec::new();
    // The first byte may take as long as the connection is idle; the rest must come.
    let idle = if first { Duration::from_secs(10) } else { KEEP_ALIVE_IDLE };
    loop {
        let mut line = Vec::new();
        let n = match tokio::time::timeout(if head.is_empty() { idle } else { Duration::from_secs(10) }, r.read_until(b'\n', &mut line))
            .await
        {
            Ok(Ok(n)) => n,
            Ok(Err(_)) => return Ok(None),
            Err(_) => return if head.is_empty() { Ok(None) } else { Err(Resp::error(408, "timeout", "the request did not come in time")) },
        };
        if n == 0 {
            return Ok(None);
        }
        // (A blank line before the request line is allowed to be skipped.)
        if head.is_empty() && (line == b"\r\n" || line == b"\n") {
            continue;
        }
        head.extend_from_slice(&line);
        if head.len() > HEAD_MAX {
            return Err(Resp::error(431, "head", "the request's head is too long"));
        }
        if line == b"\r\n" || line == b"\n" {
            break;
        }
    }
    let text = String::from_utf8_lossy(&head).into_owned();
    let mut lines = text.split('\n').map(|l| l.trim_end_matches('\r'));
    let first_line = lines.next().unwrap_or("");
    let mut parts = first_line.split(' ');
    let (method, target, proto) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if method.is_empty() || !target.starts_with('/') || !proto.starts_with("HTTP/1.") {
        return Err(Resp::error(400, "bad", "not an HTTP/1.1 request"));
    }
    let mut headers = Vec::new();
    for l in lines.take_while(|l| !l.is_empty()) {
        let Some((k, v)) = l.split_once(':') else { return Err(Resp::error(400, "bad", "a header without a colon")) };
        headers.push((k.trim().to_string(), v.trim().to_string()));
    }
    let find = |n: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.clone());
    if find("transfer-encoding").is_some_and(|v| !v.eq_ignore_ascii_case("identity")) {
        return Err(Resp::error(501, "chunked", "send the body with a Content-Length (chunked bodies are not taken)"));
    }
    let len = match find("content-length") {
        Some(v) => v.parse::<usize>().map_err(|_| Resp::error(400, "bad", "Content-Length is not a number"))?,
        None => 0,
    };
    if len > BODY_MAX {
        return Err(Resp::error(413, "size", "the body is too long"));
    }
    let mut body = vec![0u8; len];
    if len > 0 {
        match tokio::time::timeout(Duration::from_secs(10), r.read_exact(&mut body)).await {
            Ok(Ok(_)) => {}
            _ => return Err(Resp::error(408, "timeout", "the body did not come in time")),
        }
    }
    Ok(Some(Req { method: method.to_string(), path: target.to_string(), headers, body }))
}

async fn write_response<W: AsyncWriteExt + Unpin>(w: &mut W, resp: &Resp, keep: bool) -> std::io::Result<()> {
    let mut out = format!("HTTP/1.1 {} {}\r\n", resp.status, reason(resp.status));
    for (k, v) in &resp.headers {
        out += &format!("{k}: {v}\r\n");
    }
    if resp.status != 204 {
        out += &format!("Content-Length: {}\r\n", resp.body.len());
    }
    out += &format!(
        "Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: {}\r\n\r\n",
        if keep { "keep-alive" } else { "close" }
    );
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(&resp.body);
    w.write_all(&bytes).await?;
    w.flush().await
}

/// A request on its way: the host's connection, the id of the request (to cancel it), and where its answer will come.
type Started<T> = (Arc<Client>, u64, std::sync::mpsc::Receiver<Result<T, ClientError>>);

type Reader = BufReader<tokio::net::tcp::OwnedReadHalf>;

async fn serve_connection(http: Arc<Http>, stream: tokio::net::TcpStream) {
    let _ = stream.set_nodelay(true);
    let (rd, mut wr) = stream.into_split();
    let mut rd = BufReader::new(rd);
    let mut first = true;
    loop {
        let req = match read_request(&mut rd, first).await {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(resp) => {
                let _ = write_response(&mut wr, &resp, false).await;
                return;
            }
        };
        first = false;
        let keep = req.header("connection").is_none_or(|c| !c.eq_ignore_ascii_case("close"));
        let path = req.path.split('?').next().unwrap_or("").to_string();
        let resp = if let Some(r) = http.pre(&req) {
            r
        } else if path == "/v1/suggest" {
            match Http::suggest_request(&req) {
                Err(r) => r,
                Ok(sr) => match suggest_cancellable(&http, sr, &mut rd).await {
                    // The connection closed while it waited: the request was cancelled, and there is nobody to answer.
                    None => return,
                    Some(r) => r,
                },
            }
        } else if path == "/v1/correct" {
            match Http::correct_request(&req) {
                Err(r) => r,
                Ok(cr) => {
                    http.busy.fetch_add(1, Ordering::SeqCst);
                    let out = cancellable(&http, &mut rd, move |c| c.correct_async(&cr), Http::correction).await;
                    http.busy.fetch_sub(1, Ordering::SeqCst);
                    match out {
                        None => return,
                        Some(r) => r,
                    }
                }
            }
        } else {
            let h = http.clone();
            http.busy.fetch_add(1, Ordering::SeqCst);
            let r = tokio::task::spawn_blocking({
                let req = req.clone();
                move || h.handle(&req)
            })
            .await
            .unwrap_or_else(|_| Resp::error(500, "internal", "the request could not be handled"));
            http.busy.fetch_sub(1, Ordering::SeqCst);
            r
        };
        let resp = http.cors(&req, resp);
        if write_response(&mut wr, &resp, keep).await.is_err() || !keep {
            return;
        }
    }
}

/// Asks for a suggestion and waits for it; when the connection closes first, the request is cancelled (the person typed on, or the
/// program gave up) and None is returned.
async fn suggest_cancellable(http: &Arc<Http>, req: SuggestRequest, rd: &mut Reader) -> Option<Resp> {
    http.busy.fetch_add(1, Ordering::SeqCst);
    let out = suggest_inner(http, req, rd).await;
    http.busy.fetch_sub(1, Ordering::SeqCst);
    out
}

async fn suggest_inner(http: &Arc<Http>, req: SuggestRequest, rd: &mut Reader) -> Option<Resp> {
    cancellable(http, rd, move |c| c.suggest_async(&req), Http::suggestion).await
}

/// Sends a request to the host with `start` and waits for its answer; when the connection closes first, the request is cancelled.
async fn cancellable<T: Send + 'static>(
    http: &Arc<Http>,
    rd: &mut Reader,
    start: impl FnOnce(&Client) -> Result<(u64, std::sync::mpsc::Receiver<Result<T, ClientError>>), ClientError> + Send + 'static,
    to_resp: fn(Result<T, ClientError>) -> Resp,
) -> Option<Resp> {
    let h = http.clone();
    let started = tokio::task::spawn_blocking(move || -> Result<Started<T>, ClientError> {
        let c = h.client()?;
        let (id, rx) = start(&c)?;
        Ok((c, id, rx))
    })
    .await;
    let (client, id, rx) = match started {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => return Some(error_of(e)),
        Err(_) => return Some(Resp::error(500, "internal", "the request could not be sent")),
    };
    let mut wait = tokio::task::spawn_blocking(move || rx.recv());
    // Pipelined bytes (the next request) do not mean the connection closed: they stop the watching, not the waiting.
    let mut watching = rd.buffer().is_empty();
    loop {
        tokio::select! {
            r = &mut wait => {
                return Some(match r {
                    Ok(Ok(s)) => to_resp(s),
                    _ => Resp::error(503, "host", "the engine host ended the connection"),
                });
            }
            n = async { if watching { rd.fill_buf().await.map(|b| b.len()) } else { std::future::pending().await } } => match n {
                Ok(0) | Err(_) => {
                    let _ = tokio::task::spawn_blocking(move || client.cancel(id)).await;
                    return None;
                }
                Ok(_) => watching = false,
            }
        }
    }
}

// ---- running ------------------------------------------------------------------------------------------------------------------

/// A token from the system's random numbers: 32 bytes as hex.
pub fn new_token() -> String {
    let mut b = [0u8; 32];
    if getrandom::fill(&mut b).is_err() {
        // (Not reached on any system the program runs on; but never a token that is the same every time.)
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        for (i, x) in b.iter_mut().enumerate() {
            *x = ((t >> ((i % 16) * 8)) as u8) ^ (std::process::id() as u8).wrapping_mul(i as u8 + 1);
        }
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The token kept in `<data>/http-token`, or a new one kept there (0600).
pub fn kept_token(paths: &Paths) -> std::io::Result<String> {
    let file = paths.data.join("http-token");
    if let Ok(t) = std::fs::read_to_string(&file) {
        let t = t.trim();
        if t.len() >= 32 && t.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(t.to_string());
        }
    }
    crate::lock::private_dir(&paths.data)?;
    let t = new_token();
    crate::procs::write_private(&file, t.as_bytes())?;
    Ok(t)
}

/// Serves on `listener` until the task is dropped (tests call this with a listener of their own).
pub async fn serve(http: Arc<Http>, listener: TcpListener) {
    let h = http.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let h2 = h.clone();
            let _ = tokio::task::spawn_blocking(move || h2.let_go_when_idle()).await;
        }
    });
    loop {
        match listener.accept().await {
            Ok((s, _)) => {
                tokio::spawn(serve_connection(http.clone(), s));
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
}

pub fn run(rest: &[String]) -> ExitCode {
    let usage = |why: &str| {
        eprintln!("grayling http: {why}\n(grayling http --help says how)");
        ExitCode::from(2)
    };
    let mut port = DEFAULT_PORT;
    let (mut token, mut no_token, mut origin) = (None::<String>, false, None::<String>);
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--port" => match it.next().and_then(|v| v.parse::<u16>().ok()) {
                Some(p) => port = p,
                None => return usage("--port needs a port number (0 takes a free one)"),
            },
            "--token" => match it.next().filter(|t| t.len() >= 16 && t.chars().all(|c| c.is_ascii_graphic() && c != ',')) {
                Some(t) => token = Some(t.clone()),
                None => return usage("--token needs a token of at least 16 characters"),
            },
            "--no-token" => no_token = true,
            "--origin" => match it.next().filter(|o| o.starts_with("http://") || o.starts_with("https://")) {
                Some(o) => origin = Some(o.trim_end_matches('/').to_string()),
                None => return usage("--origin needs an origin such as https://example.org"),
            },
            other => return usage(&format!("not understood: {other}")),
        }
    }
    if no_token && token.is_some() {
        return usage("--token and --no-token do not go together");
    }
    let paths = match Paths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("grayling http: {e}");
            return ExitCode::from(1);
        }
    };
    let token = if no_token {
        None
    } else {
        match token.map(Ok).unwrap_or_else(|| kept_token(&paths)) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("grayling http: the token could not be kept in the data folder: {e}");
                return ExitCode::from(1);
            }
        }
    };
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("grayling http: {e}");
            return ExitCode::from(1);
        }
    };
    rt.block_on(async move {
        let listener = match TcpListener::bind(("127.0.0.1", port)).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("grayling http: cannot listen on 127.0.0.1:{port}: {e}");
                return ExitCode::from(1);
            }
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
        let out = std::io::stdout();
        let mut o = out.lock();
        let _ = writeln!(o, "grayling http: listening on http://127.0.0.1:{port}");
        match &token {
            Some(t) => {
                let _ = writeln!(o, "token: {t}");
            }
            None => {
                let _ = writeln!(o, "no token: anything on this computer that reaches the port may use it");
            }
        }
        let _ = o.flush();
        drop(o);
        let http = Http::new(Config { port, token, origin });
        tokio::select! {
            _ = serve(http, listener) => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        ExitCode::SUCCESS
    })
}

// ---- the description of the API ------------------------------------------------------------------------------------------------

pub fn openapi(port: u16) -> Value {
    let err =
        json!({ "description": "An error", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Error" } } } });
    let state = json!({ "description": "The settings and the status", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/State" } } } });
    json!({
        "openapi": "3.0.3",
        "info": {
            "title": "Grayling HTTP API",
            "version": "1",
            "description": "Word suggestions as you type, from the engine on this computer. A client of the engine host (docs/protocol.md): the same requests and answers, as JSON over HTTP on 127.0.0.1."
        },
        "servers": [{ "url": format!("http://127.0.0.1:{port}") }],
        "security": [{ "token": [] }],
        "paths": {
            "/v1/suggest": { "post": {
                "summary": "The rest of the word at the caret, the next word, and a fix of a word typed wrong",
                "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/SuggestRequest" } } } },
                "responses": {
                    "200": { "description": "The answer", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Answer" } } } },
                    "204": { "description": "No answer; the header Grayling-None says why: starting, dropped, memory, failed, off or elsewhere" },
                    "400": err, "401": err, "403": err
                }
            } },
            "/v1/correct": { "post": {
                "summary": "Whole-sentence correction (a preview): the sentence the person has just finished, fixed (each change gated) or improved",
                "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CorrectRequest" } } } },
                "responses": {
                    "200": { "description": "The correction", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Correction" } } } },
                    "204": { "description": "No correction; the header Grayling-None says why: off, no language model, nothing to fix, busy, starting, dropped, memory or failed" },
                    "400": err, "401": err, "403": err
                }
            } },
            "/v1/warm": { "post": { "summary": "A text box got the focus: load what is set up (the first call starts the set-up)", "responses": { "200": state } } },
            "/v1/retry": { "post": { "summary": "Try again now: forget the failures that stand and start set-up and the language model's download at once (a download goes on from what is there)", "responses": { "200": state } } },
            "/v1/state": { "get": { "summary": "The settings and the status", "responses": { "200": state } } },
            "/v1/settings": { "put": {
                "summary": "Change some settings (shared by every client)",
                "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Settings" } } } },
                "responses": { "200": state, "400": err }
            } },
            "/v1/usage": { "post": {
                "summary": "Add counts (and judged guesses) of what suggestions did: never any text",
                "requestBody": { "required": true, "content": { "application/json": { "schema": { "type": "object", "properties": { "counts": { "type": "object", "additionalProperties": { "type": "integer", "minimum": 0, "maximum": 5000 } }, "judged": { "type": "object" } } } } } },
                "responses": { "200": { "description": "This client's usage and thresholds" }, "400": err }
            } },
            "/v1/keep": { "post": {
                "summary": "Keep a word as typed: it is never offered as a typo again",
                "requestBody": { "required": true, "content": { "application/json": { "schema": { "type": "object", "required": ["word"], "properties": { "word": { "type": "string" } } } } } },
                "responses": { "200": { "description": "How many words are kept" }, "400": err }
            } },
            "/v1/session": { "post": {
                "summary": "A chat session's earlier texts, for its cache",
                "requestBody": { "required": true, "content": { "application/json": { "schema": { "type": "object", "required": ["session", "texts"], "properties": { "session": { "type": "string" }, "texts": { "type": "array", "items": { "type": "string" } }, "own": { "type": "array", "items": { "type": "boolean" } } } } } } },
                "responses": { "200": { "description": "ok" } }
            } },
            "/v1/openapi.json": { "get": { "summary": "This description (needs no token)", "security": [], "responses": { "200": { "description": "OpenAPI 3" } } } }
        },
        "components": {
            "securitySchemes": { "token": { "type": "http", "scheme": "bearer" } },
            "schemas": {
                "Error": { "type": "object", "properties": { "error": { "type": "object", "properties": { "code": { "type": "string" }, "message": { "type": "string" } } } } },
                "SuggestRequest": { "type": "object", "required": ["text"], "properties": {
                    "text": { "type": "string", "description": "The text before the caret" },
                    "after": { "type": "string", "description": "The text after the caret" },
                    "surface": { "type": "string", "enum": ["text", "chat", "doc"] },
                    "reply": { "type": "string" }, "prev": { "type": "string" }, "doc": { "type": "string" }, "session": { "type": "string" },
                    "apart": { "type": "boolean" }, "want": { "type": "string", "enum": ["all", "fix"] }, "fix": { "type": "boolean", "default": true },
                    "precision": { "type": "number", "description": "How sure it must be to show: 0.2 (the default) to 0.6" },
                    "next": { "type": "boolean" }, "cache": { "type": "boolean" }, "switch": { "type": "boolean" },
                    "tab": { "type": "string", "description": "A text box: a newer request of the same tab drops the one before" }
                } },
                "CorrectRequest": { "type": "object", "required": ["text"], "properties": {
                    "text": { "type": "string", "description": "The sentence, at most 400 characters" },
                    "before": { "type": "string", "description": "The text before the sentence (context; not used yet)" },
                    "mode": { "type": "string", "enum": ["fix", "improve"], "default": "fix" },
                    "lang": { "type": "string", "description": "The language of the sentence, when known (en, el, de-AT)" },
                    "tab": { "type": "string", "description": "A text box: a newer request of the same tab drops the one before" }
                } },
                "Correction": { "type": "object", "properties": {
                    "text": { "type": "string", "description": "The sentence with every edit applied (fix), or the rewrite (improve)" },
                    "edits": { "type": "array", "description": "In order, for the request's text, offsets in characters", "items": { "type": "object", "properties": {
                        "start": { "type": "integer" }, "end": { "type": "integer" }, "replacement": { "type": "string" },
                        "kind": { "type": "string", "enum": ["case", "punct", "slip_nonword", "slip_word", "word_ins", "word_del", "other"] } } } },
                    "ms": { "type": "object" }
                } },
                "Answer": { "type": "object", "properties": {
                    "word": { "type": "string", "description": "The rest of the word being typed" },
                    "next": { "type": "string", "description": "The word after it, with its leading space" },
                    "conf": { "type": "number" }, "conf_next": { "type": "number" }, "theta": { "type": "number" },
                    "show": { "type": "boolean" }, "show_next": { "type": "boolean" },
                    "plan": { "type": "string", "enum": ["mix", "llm", "slm"] }, "lang": { "type": "string" }, "model": { "type": "string" },
                    "fix": { "type": "object", "properties": { "back": { "type": "integer" }, "typed": { "type": "string" }, "word": { "type": "string" }, "conf": { "type": "number" }, "open": { "type": "boolean" } } },
                    "ms": { "type": "object" }
                } },
                "Settings": { "type": "object", "properties": {
                    "llm": { "type": "string", "enum": ["auto", "on", "off"] }, "quant": { "type": "string", "enum": ["q8", "q4"] },
                    "threads": { "type": "integer", "minimum": 0, "maximum": 32 }, "personalise": { "type": "boolean" },
                    "schedule": { "type": "string", "enum": ["nightly", "weekly", "manual"] },
                    "user_weight": { "type": "integer", "minimum": 1, "maximum": 16 }, "train_threads": { "type": "integer", "minimum": 0, "maximum": 64 }, "train_gpu": { "type": "boolean" },
                    "mirror": { "type": "string", "maxLength": 200, "pattern": "^(https://[^ ]+)?$", "description": "Where downloads come from: empty, or the https address of a mirror of Hugging Face. Every file is checked against its pinned checksum either way" }
                } },
                "State": { "type": "object", "properties": { "settings": { "$ref": "#/components/schemas/Settings" }, "status": { "type": "object" } } }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http(token: Option<&str>, origin: Option<&str>) -> Arc<Http> {
        Http::with_options(
            Config { port: 4774, token: token.map(String::from), origin: origin.map(String::from) },
            Options::new("http", "0.0.0"),
        )
    }

    fn req(method: &str, path: &str, headers: &[(&str, &str)]) -> Req {
        let mut h: Vec<(String, String)> = vec![("Host".into(), "127.0.0.1:4774".into())];
        h.extend(headers.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        Req { method: method.into(), path: path.into(), headers: h, body: Vec::new() }
    }

    #[test]
    fn the_host_header_must_be_ours() {
        let h = http(None, None);
        assert!(h.pre(&req("GET", "/v1/state", &[])).is_none());
        let mut r = req("GET", "/v1/state", &[]);
        r.headers[0].1 = "localhost:4774".into();
        assert!(h.pre(&r).is_none());
        for bad in ["evil.example:4774", "127.0.0.1", "127.0.0.1:80", "localhost.evil.example:4774", ""] {
            r.headers[0].1 = bad.into();
            assert_eq!(h.pre(&r).unwrap().status, 403, "{bad}");
        }
        r.headers.clear();
        assert_eq!(h.pre(&r).unwrap().status, 403, "no Host header");
    }

    #[test]
    fn the_token_is_needed_except_for_the_description() {
        let h = http(Some("0123456789abcdef0123456789abcdef"), None);
        assert_eq!(h.pre(&req("GET", "/v1/state", &[])).unwrap().status, 401);
        assert_eq!(h.pre(&req("GET", "/v1/state", &[("Authorization", "Bearer nope")])).unwrap().status, 401);
        assert_eq!(h.pre(&req("GET", "/v1/state", &[("Authorization", "Basic 0123456789abcdef0123456789abcdef")])).unwrap().status, 401);
        assert!(h.pre(&req("GET", "/v1/state", &[("authorization", "Bearer 0123456789abcdef0123456789abcdef")])).is_none());
        assert!(h.pre(&req("GET", "/v1/openapi.json", &[])).is_none());
        let no = http(None, None);
        assert!(no.pre(&req("GET", "/v1/state", &[])).is_none());
    }

    #[test]
    fn a_web_page_needs_its_origin_named() {
        let h = http(None, None);
        assert_eq!(h.pre(&req("POST", "/v1/suggest", &[("Origin", "https://evil.example")])).unwrap().status, 403);
        assert_eq!(h.pre(&req("OPTIONS", "/v1/suggest", &[])).unwrap().status, 405);
        let h = http(None, Some("https://app.example"));
        assert_eq!(h.pre(&req("POST", "/v1/suggest", &[("Origin", "https://evil.example")])).unwrap().status, 403);
        assert!(h.pre(&req("POST", "/v1/suggest", &[("Origin", "https://app.example")])).is_none());
        let pre = h.pre(&req("OPTIONS", "/v1/suggest", &[("Origin", "https://app.example")])).unwrap();
        assert_eq!(pre.status, 204);
        // The connection puts the headers on every answer: a preflight's has them once all the same.
        let pre = h.cors(&req("OPTIONS", "/v1/suggest", &[("Origin", "https://app.example")]), pre);
        let allowed: Vec<_> = pre.headers.iter().filter(|(k, _)| k == "Access-Control-Allow-Origin").collect();
        assert_eq!(allowed.len(), 1, "{allowed:?}");
        assert_eq!(allowed[0].1, "https://app.example");
        let r = req("GET", "/v1/state", &[("Origin", "https://app.example")]);
        let out = h.cors(&r, Resp::empty(200));
        assert!(out.headers.iter().any(|(k, _)| k == "Access-Control-Allow-Origin"));
        // Without an origin there is no CORS header.
        assert!(h.cors(&req("GET", "/v1/state", &[]), Resp::empty(200)).headers.is_empty());
    }

    #[test]
    fn a_suggest_request_is_checked() {
        let mut r = req("POST", "/v1/suggest", &[]);
        r.body = br#"{"text": "Dear Anna, I hope you are we", "fix": true, "tab": "a", "nonsense": 1}"#.to_vec();
        let s = Http::suggest_request(&r).unwrap();
        assert_eq!((s.text.as_str(), s.fix, s.tab.as_deref()), ("Dear Anna, I hope you are we", true, Some("a")));
        r.body = br#"{"text": "Dear"}"#.to_vec();
        assert!(Http::suggest_request(&r).unwrap().fix, "a word typed wrong is looked for by default");
        r.body = br#"{"text": "Dear", "fix": false}"#.to_vec();
        assert!(!Http::suggest_request(&r).unwrap().fix);
        r.body = b"[1]".to_vec();
        assert_eq!(Http::suggest_request(&r).unwrap_err().status, 400);
        r.body = b"{".to_vec();
        assert_eq!(Http::suggest_request(&r).unwrap_err().status, 400);
        assert_eq!(Http::suggest_request(&req("GET", "/v1/suggest", &[])).unwrap_err().status, 405);
    }

    #[test]
    fn a_correct_request_is_checked() {
        let mut r = req("POST", "/v1/correct", &[]);
        r.body = br#"{"text": "i went teh store.", "mode": "improve", "tab": "a", "nonsense": 1}"#.to_vec();
        let c = Http::correct_request(&r).unwrap();
        assert_eq!((c.text.as_str(), c.mode, c.tab.as_deref()), ("i went teh store.", CorrectMode::Improve, Some("a")));
        r.body = br#"{"text": "x"}"#.to_vec();
        assert_eq!(Http::correct_request(&r).unwrap().mode, CorrectMode::Fix);
        r.body = format!(r#"{{"text": "{}"}}"#, "x".repeat(401)).into_bytes();
        assert_eq!(Http::correct_request(&r).unwrap_err().status, 400);
        r.body = br#"{"text": "x", "mode": "shout"}"#.to_vec();
        assert_eq!(Http::correct_request(&r).unwrap_err().status, 400);
        assert_eq!(Http::correct_request(&req("GET", "/v1/correct", &[])).unwrap_err().status, 405);
    }

    #[test]
    fn tokens_are_long_and_never_the_same() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        assert!(eq_constant_time("abc", "abc") && !eq_constant_time("abc", "abd") && !eq_constant_time("abc", "ab"));
    }

    #[test]
    fn the_description_names_every_route() {
        let d = openapi(4774);
        for p in [
            "/v1/suggest",
            "/v1/correct",
            "/v1/warm",
            "/v1/retry",
            "/v1/state",
            "/v1/settings",
            "/v1/usage",
            "/v1/keep",
            "/v1/openapi.json",
        ] {
            assert!(d["paths"].get(p).is_some(), "{p}");
        }
    }
}
