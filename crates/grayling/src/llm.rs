//! The client of llama-server (llama.cpp), which runs Qwen3.5-0.8B-Base: the next-token distribution after a prompt of token ids.
//!
//! POST {url}/completion with {"prompt": [ids], "n_predict": 1, "n_probs": k, "temperature": 0, "cache_prompt": true}; the answer's
//! completion_probabilities[0].top_logprobs lists the k most likely ids with their log-probabilities (about 27 ms a step at 4 threads,
//! 87 KB of JSON at k = 1000). The server keeps the prompt's state between calls, so a prompt that extends the last one costs a token.
//! One persistent connection; one request at a time. Plain HTTP/1.1 over std's TcpStream: no HTTP crate.

#[cfg(feature = "native")]
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::rows::Row;

/// The prompt the server sees is at most this many tokens.
pub const MAX_PROMPT_TOKENS: usize = 1500;
/// A prompt over the limit loses its front in steps of this many tokens, so the cut stays put while the person types.
const CUT_STEP: usize = 300;
/// A step of the small language model takes about 30 ms: a server that needs 2 s is hung.
pub const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// The language model's top of the next-token distribution: the ids and their log-probabilities.
pub trait LargeModel: Send {
    fn top_logprobs(&mut self, prompt: &[u32]) -> Result<Vec<(u32, f32)>>;

    /// Whole-sentence correction: the greedy answer to a text prompt with the correction adapter on, and its tokens' log-probabilities.
    /// `stop` is asked while waiting: when it says true the request is given up (`Error::Cancelled`) and the server's work for it ends.
    /// A model without the adapter says `Error::LlmUnavailable`.
    fn complete(&mut self, _prompt: &str, _n_predict: u32, _stop: Option<&dyn Fn() -> bool>) -> Result<crate::correct::Completion> {
        Err(crate::Error::LlmUnavailable("this language model has no correction adapter".into()))
    }
}

/// The prompt as the server should see it. Up to `MAX_PROMPT_TOKENS` it is whole. Over that, the front is dropped in whole steps of
/// `CUT_STEP` (the least that brings it to the limit or less: 1501 tokens become 1201): the cut point then stays where it is for the
/// next `CUT_STEP` tokens, so the server's cached prompt is still a prefix of the next request's, as it would not be if the front
/// slid by one token at every step.
pub fn cut_prompt(ids: &[u32]) -> &[u32] {
    let n = ids.len();
    if n <= MAX_PROMPT_TOKENS {
        return ids;
    }
    let drop = (n - MAX_PROMPT_TOKENS).div_ceil(CUT_STEP) * CUT_STEP;
    &ids[drop..]
}

/// A probability vector over `v` ids from the top-k list. The missing mass r = 1 - sum(top-k) goes to the other ids in proportion to
/// `tail` (the small model's probabilities); with no tail they get 0. Ids outside 0..v are left out.
pub fn dense_from_top(top: &[(u32, f32)], v: usize, tail: Option<&[f32]>) -> Row {
    let kept: Vec<(usize, f64)> = top.iter().filter(|(i, _)| (*i as usize) < v).map(|&(i, lp)| (i as usize, (lp as f64).exp())).collect();
    let r = 1.0 - kept.iter().map(|e| e.1).sum::<f64>();
    let mut p = vec![0.0f32; v];
    if let (Some(tail), true) = (tail, r > 0.0) {
        let mut t: Vec<f64> = (0..v).map(|i| tail.get(i).copied().unwrap_or(0.0) as f64).collect();
        for &(i, _) in &kept {
            t[i] = 0.0;
        }
        let s: f64 = t.iter().sum();
        if s > 0.0 {
            for (x, &ti) in p.iter_mut().zip(&t) {
                *x = (ti * (r / s)) as f32;
            }
        }
    }
    for &(i, pr) in &kept {
        p[i] = pr as f32;
    }
    p.into()
}

#[cfg(feature = "native")]
#[derive(Serialize)]
struct Body<'a> {
    prompt: &'a [u32],
    n_predict: u32,
    n_probs: usize,
    temperature: u8,
    cache_prompt: bool,
    /// With the correction adapter loaded the server wants to be told its scale in every request (llama.cpp does not take 0 for a request
    /// without the field): 0 here, so that a suggestion is the base model's, exactly. And the slot: the first, the second is the corrections'.
    #[serde(skip_serializing_if = "Option::is_none")]
    lora: Option<[LoraScale; 1]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    id_slot: Option<u8>,
}

#[cfg(feature = "native")]
#[derive(Serialize)]
struct LoraScale {
    id: u8,
    scale: f32,
}

/// Only the part of the answer that is read: the first step's top list.
#[cfg(feature = "native")]
#[derive(Deserialize)]
struct Answer {
    completion_probabilities: Vec<Step>,
}

#[cfg(feature = "native")]
#[derive(Deserialize)]
struct Step {
    top_logprobs: Vec<Top>,
}

#[cfg(feature = "native")]
#[derive(Deserialize)]
struct Top {
    id: i64,
    logprob: f64,
}

/// A request that did not get an answer. `Gone`: the connection was closed before any of the answer came, which a kept connection
/// the server closed meanwhile does (worth one more try on a new connection). `Failed`: anything else (timeouts, refusals, a broken
/// answer), which is not waited for twice.
#[cfg(feature = "native")]
enum Fail {
    Gone(String),
    Failed(String),
}

#[cfg(feature = "native")]
fn classify(e: std::io::Error) -> Fail {
    use std::io::ErrorKind::*;
    match e.kind() {
        ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof => Fail::Gone(e.to_string()),
        _ => Fail::Failed(e.to_string()),
    }
}

/// The largest answer read (a llama-server answer at k = 1000 is about 87 KB).
#[cfg(feature = "native")]
const MAX_ANSWER: usize = 64 << 20;

/// The client of llama-server at a http:// address. Opens one connection, keeps it between calls, and opens it again when the
/// server closed it.
#[cfg(feature = "native")]
pub struct LlamaClient {
    host: String,
    port: u16,
    base: String,
    k: usize,
    timeout: std::time::Duration,
    conn: Option<std::io::BufReader<std::net::TcpStream>>,
    /// The server has the correction adapter loaded (and a second slot): every suggestion says so, with the adapter off.
    adapter: bool,
}

#[cfg(feature = "native")]
impl LlamaClient {
    /// A client for the server at `url` (`http://host:port/base`; the scheme may be left out). Nothing is connected yet.
    pub fn new(url: &str, k: usize, timeout: std::time::Duration) -> Result<LlamaClient> {
        let rest = match url.split_once("://") {
            Some(("http", rest)) => rest,
            Some(_) => return Err(crate::Error::Model("the language model must be on http".into())),
            None => url,
        };
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        if authority.contains('@') {
            return Err(crate::Error::Model("the language model's address has a user name, which is not supported".into()));
        }
        let (host, port) = split_authority(authority)?;
        Ok(LlamaClient {
            host: if host.is_empty() { "127.0.0.1".to_string() } else { host.to_string() },
            port,
            base: path.trim_end_matches('/').to_string(),
            k,
            timeout: timeout.max(std::time::Duration::from_millis(1)),
            conn: None,
            adapter: false,
        })
    }

    /// The server was started with the correction adapter (`--lora … --lora-init-without-apply`, two slots): suggestions send the adapter's
    /// scale 0 and the first slot, `complete` scale 1 and the second.
    pub fn with_adapter(mut self, adapter: bool) -> LlamaClient {
        self.adapter = adapter;
        self
    }

    fn connect(&self) -> std::result::Result<std::io::BufReader<std::net::TcpStream>, Fail> {
        use std::net::ToSocketAddrs;
        let addrs = (self.host.as_str(), self.port).to_socket_addrs().map_err(|e| Fail::Failed(e.to_string()))?;
        let mut last = None;
        for addr in addrs {
            match std::net::TcpStream::connect_timeout(&addr, self.timeout) {
                Ok(s) => {
                    s.set_read_timeout(Some(self.timeout)).map_err(|e| Fail::Failed(e.to_string()))?;
                    s.set_write_timeout(Some(self.timeout)).map_err(|e| Fail::Failed(e.to_string()))?;
                    let _ = s.set_nodelay(true);
                    return Ok(std::io::BufReader::with_capacity(1 << 16, s));
                }
                Err(e) => last = Some(e),
            }
        }
        Err(Fail::Failed(match last {
            Some(e) => e.to_string(),
            None => format!("no address for {}", self.host),
        }))
    }

    /// One POST on the kept connection (or a new one). Returns the answer's body, or why there is none.
    fn try_post(&mut self, body: &[u8]) -> std::result::Result<Vec<u8>, Fail> {
        if self.conn.is_none() {
            self.conn = Some(self.connect()?);
        }
        let reader = self.conn.as_mut().expect("connected just above");
        let head = format!(
            "POST {}/completion HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
            self.base,
            self.host,
            self.port,
            body.len()
        );
        let mut out = Vec::with_capacity(head.len() + body.len());
        out.extend_from_slice(head.as_bytes());
        out.extend_from_slice(body);
        {
            use std::io::Write;
            let stream = reader.get_mut();
            stream.write_all(&out).map_err(classify)?;
            stream.flush().map_err(classify)?;
        }
        let (status, data, keep) = read_answer(reader)?;
        if !keep {
            self.conn = None;
        }
        if status != 200 {
            self.conn = None;
            return Err(Fail::Failed(format!("answered {status}: {:?}", String::from_utf8_lossy(&data[..data.len().min(200)]))));
        }
        Ok(data)
    }

    fn post(&mut self, body: &[u8]) -> Result<Vec<u8>> {
        for attempt in 0..2 {
            let reused = self.conn.is_some();
            match self.try_post(body) {
                Ok(data) => return Ok(data),
                Err(Fail::Gone(_)) if reused && attempt == 0 => self.conn = None,
                Err(Fail::Gone(e)) => {
                    self.conn = None;
                    return Err(crate::Error::LlmUnavailable(format!("llama-server is not reachable: {e}")));
                }
                Err(Fail::Failed(e)) => {
                    self.conn = None;
                    return Err(crate::Error::LlmUnavailable(format!("llama-server is not answering: {e}")));
                }
            }
        }
        Err(crate::Error::LlmUnavailable("llama-server is not reachable".into()))
    }

    /// One request with n_predict tokens: the first step's top list, with the ids that fit u32.
    fn ask(&mut self, ids: &[u32], n_predict: u32) -> Result<Vec<(u32, f32)>> {
        let (lora, id_slot) = if self.adapter { (Some([LoraScale { id: 0, scale: 0.0 }]), Some(0)) } else { (None, None) };
        let body = serde_json::to_vec(&Body { prompt: ids, n_predict, n_probs: self.k, temperature: 0, cache_prompt: true, lora, id_slot })
            .map_err(|e| crate::Error::Llm(e.to_string()))?;
        let data = self.post(&body)?;
        let answer: Answer =
            serde_json::from_slice(&data).map_err(|e| crate::Error::Llm(format!("llama-server answered without probabilities: {e}")))?;
        let top = answer.completion_probabilities.into_iter().next().map(|s| s.top_logprobs).unwrap_or_default();
        if top.is_empty() {
            return Err(crate::Error::Llm("llama-server answered with no probabilities".into()));
        }
        Ok(top.into_iter().filter_map(|t| u32::try_from(t.id).ok().map(|id| (id, t.logprob as f32))).collect())
    }
}

#[cfg(feature = "native")]
impl LargeModel for LlamaClient {
    fn top_logprobs(&mut self, prompt: &[u32]) -> Result<Vec<(u32, f32)>> {
        let ids = cut_prompt(prompt);
        if ids.is_empty() {
            return Err(crate::Error::Llm("an empty prompt".into()));
        }
        match self.ask(ids, 1) {
            Ok(v) => Ok(v),
            // llama-server leaves the probabilities out when the one token it sampled is a part of a character (its text is not valid
            // UTF-8 yet). Asked for two tokens it answers with the first one's probabilities, which are what is wanted.
            Err(e @ crate::Error::LlmUnavailable(_)) => Err(e),
            Err(_) => self.ask(ids, 2),
        }
    }

    fn complete(&mut self, prompt: &str, n_predict: u32, stop: Option<&dyn Fn() -> bool>) -> Result<crate::correct::Completion> {
        if !self.adapter {
            return Err(crate::Error::LlmUnavailable("the language model runs without the correction adapter".into()));
        }
        self.complete_with_adapter(prompt, n_predict, stop)
    }
}

/// A request of a body that is read with short waits, so that it can be given up.
#[cfg(feature = "native")]
impl LlamaClient {
    fn complete_with_adapter(
        &mut self,
        prompt: &str,
        n_predict: u32,
        stop: Option<&dyn Fn() -> bool>,
    ) -> Result<crate::correct::Completion> {
        use std::io::{Read, Write};
        let body = serde_json::json!({
            "prompt": prompt, "n_predict": n_predict, "temperature": 0, "top_k": 1, "stop": ["\n"], "cache_prompt": true, "n_probs": 2,
            "lora": [{"id": 0, "scale": 1.0}], "id_slot": 1,
        })
        .to_string();
        let gone = |e: std::io::Error| crate::Error::LlmUnavailable(format!("llama-server is not reachable: {e}"));
        // A connection of its own for each: giving up is closing it, and the server then ends its work for the request.
        let addr = {
            use std::net::ToSocketAddrs;
            (self.host.as_str(), self.port)
                .to_socket_addrs()
                .map_err(gone)?
                .next()
                .ok_or_else(|| crate::Error::LlmUnavailable("no address".into()))?
        };
        let mut s = std::net::TcpStream::connect_timeout(&addr, self.timeout).map_err(gone)?;
        let _ = s.set_nodelay(true);
        s.set_write_timeout(Some(self.timeout)).map_err(gone)?;
        let head = format!(
            "POST {}/completion HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.base,
            self.host,
            self.port,
            body.len()
        );
        s.write_all(head.as_bytes()).and_then(|_| s.write_all(body.as_bytes())).map_err(gone)?;
        s.set_read_timeout(Some(std::time::Duration::from_millis(15))).map_err(gone)?;
        let end = std::time::Instant::now() + COMPLETE_LIMIT;
        let mut raw: Vec<u8> = Vec::new();
        let mut buf = [0u8; 16 * 1024];
        loop {
            if stop.is_some_and(|f| f()) {
                return Err(crate::Error::Cancelled);
            }
            if std::time::Instant::now() > end {
                return Err(crate::Error::LlmUnavailable("llama-server did not answer in time".into()));
            }
            match s.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    raw.extend_from_slice(&buf[..n]);
                    if raw.len() > MAX_ANSWER {
                        return Err(crate::Error::Llm("the answer is too long".into()));
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted
                    ) => {}
                Err(e) => return Err(gone(e)),
            }
        }
        let (status, data) = split_response(&raw)
            .ok_or_else(|| crate::Error::LlmUnavailable("llama-server answered with something that is not HTTP".into()))?;
        if status != 200 {
            return Err(crate::Error::LlmUnavailable(format!("llama-server answered {status}")));
        }
        completion_from(&data)
    }
}

/// How long a correction may take in all (the host cancels one at 10 s).
#[cfg(feature = "native")]
const COMPLETE_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

/// The status and body of a whole HTTP/1.x answer that was read to the end of the connection (chunked bodies are put together).
#[cfg(feature = "native")]
fn split_response(raw: &[u8]) -> Option<(u16, Vec<u8>)> {
    let at = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&raw[..at]);
    let mut lines = head.lines();
    let status = lines.next()?.split_whitespace().nth(1)?.parse::<u16>().ok()?;
    let chunked = lines.any(|l| l.to_ascii_lowercase().replace(' ', "").starts_with("transfer-encoding:chunked"));
    let body = &raw[at + 4..];
    if !chunked {
        return Some((status, body.to_vec()));
    }
    let mut out = Vec::new();
    let mut rest = body;
    loop {
        let eol = rest.windows(2).position(|w| w == b"\r\n")?;
        let size = usize::from_str_radix(String::from_utf8_lossy(&rest[..eol]).split(';').next()?.trim(), 16).ok()?;
        rest = &rest[eol + 2..];
        if size == 0 {
            return Some((status, out));
        }
        if rest.len() < size {
            return None;
        }
        out.extend_from_slice(&rest[..size]);
        rest = rest.get(size + 2..)?;
    }
}

/// The text and the tokens' log-probabilities (to 4 decimals, as the gate's thresholds were fitted) of a `/completion` answer.
#[cfg(feature = "native")]
fn completion_from(data: &[u8]) -> Result<crate::correct::Completion> {
    #[derive(Deserialize)]
    struct Tok {
        token: String,
        logprob: f64,
    }
    #[derive(Deserialize)]
    struct Whole {
        content: String,
        #[serde(default)]
        completion_probabilities: Vec<Tok>,
    }
    let w: Whole =
        serde_json::from_slice(data).map_err(|e| crate::Error::Llm(format!("llama-server answered without a completion: {e}")))?;
    Ok(crate::correct::Completion {
        content: w.content,
        tokens: w
            .completion_probabilities
            .into_iter()
            .map(|t| crate::correct::Tok { text: t.token, lp: (t.logprob * 1e4).round() / 1e4 })
            .collect(),
    })
}

/// host and port of "host:port", "[v6]:port" or "host" (port 80 by default).
#[cfg(feature = "native")]
fn split_authority(a: &str) -> Result<(&str, u16)> {
    let bad = || crate::Error::Model(format!("the language model's address {a:?} has a bad port"));
    let (host, port) = if let Some(rest) = a.strip_prefix('[') {
        let end = rest.find(']').ok_or_else(bad)?;
        let after = &rest[end + 1..];
        match after.strip_prefix(':') {
            Some(p) => (&rest[..end], p),
            None if after.is_empty() => (&rest[..end], ""),
            None => return Err(bad()),
        }
    } else {
        match a.rsplit_once(':') {
            Some((h, p)) => (h, p),
            None => (a, ""),
        }
    };
    let port = if port.is_empty() { 80 } else { port.parse::<u16>().map_err(|_| bad())? };
    Ok((host, if port == 0 { 80 } else { port }))
}

/// Reads one HTTP/1.x answer: the status, the body, and whether the connection can be kept.
#[cfg(feature = "native")]
fn read_answer(r: &mut std::io::BufReader<std::net::TcpStream>) -> std::result::Result<(u16, Vec<u8>, bool), Fail> {
    use std::io::{BufRead, Read};
    let mut line = String::new();
    let n = r.read_line(&mut line).map_err(classify)?;
    if n == 0 {
        return Err(Fail::Gone("the connection was closed before the answer".into()));
    }
    let mut parts = line.split_whitespace();
    let version = parts.next().unwrap_or("");
    let status = parts.next().and_then(|s| s.parse::<u16>().ok());
    let (Some(status), true) = (status, version.starts_with("HTTP/")) else {
        return Err(Fail::Gone(format!("not an HTTP answer: {:?}", line.trim_end())));
    };
    let mut length: Option<usize> = None;
    let mut chunked = false;
    let mut close = version == "HTTP/1.0";
    loop {
        line.clear();
        let n = r.read_line(&mut line).map_err(classify)?;
        if n == 0 {
            return Err(Fail::Failed("the answer ended in its headers".into()));
        }
        let h = line.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((name, value)) = h.split_once(':') {
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-length") {
                length = value.parse().ok();
            } else if name.eq_ignore_ascii_case("transfer-encoding") {
                chunked = value.to_ascii_lowercase().contains("chunked");
            } else if name.eq_ignore_ascii_case("connection") {
                close = value.eq_ignore_ascii_case("close");
            }
        }
    }
    let mut data = Vec::new();
    if chunked {
        loop {
            line.clear();
            r.read_line(&mut line).map_err(classify)?;
            let size = line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size, 16).map_err(|_| Fail::Failed(format!("a bad chunk size {size:?}")))?;
            if size == 0 {
                // the trailers, up to the empty line
                loop {
                    line.clear();
                    let n = r.read_line(&mut line).map_err(classify)?;
                    if n == 0 || line.trim_end().is_empty() {
                        break;
                    }
                }
                break;
            }
            if data.len() + size > MAX_ANSWER {
                return Err(Fail::Failed("the answer is too long".into()));
            }
            let start = data.len();
            data.resize(start + size, 0);
            r.read_exact(&mut data[start..]).map_err(|e| Fail::Failed(e.to_string()))?;
            line.clear();
            r.read_line(&mut line).map_err(|e| Fail::Failed(e.to_string()))?;
        }
    } else if let Some(len) = length {
        if len > MAX_ANSWER {
            return Err(Fail::Failed("the answer is too long".into()));
        }
        data.resize(len, 0);
        r.read_exact(&mut data).map_err(|e| Fail::Failed(e.to_string()))?;
    } else {
        // no length: the answer runs to the close of the connection
        close = true;
        r.take(MAX_ANSWER as u64 + 1).read_to_end(&mut data).map_err(|e| Fail::Failed(e.to_string()))?;
        if data.len() > MAX_ANSWER {
            return Err(Fail::Failed("the answer is too long".into()));
        }
    }
    Ok((status, data, !close))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_prompt_loses_its_front_in_steps_so_the_cut_stays_put() {
        let ids = |n: usize| (0..n as u32).collect::<Vec<u32>>();
        assert_eq!(cut_prompt(&ids(1500)).len(), 1500);
        assert_eq!(cut_prompt(&ids(1501)).len(), 1201);
        let firsts: std::collections::BTreeSet<u32> = (1501..=1800).map(|n| cut_prompt(&ids(n))[0]).collect();
        assert_eq!(firsts.into_iter().collect::<Vec<_>>(), vec![300]);
        assert_eq!(cut_prompt(&ids(1801))[0], 600);
        for n in 1501..1900 {
            let (a, b) = (cut_prompt(&ids(n)).to_vec(), cut_prompt(&ids(n + 1)).to_vec());
            if b.len() > a.len() {
                assert_eq!(&b[..a.len()], &a[..]);
            }
            assert!(b.len() <= MAX_PROMPT_TOKENS);
        }
    }

    #[test]
    fn missing_mass_is_spread_in_proportion_to_the_small_model() {
        let v = 10;
        let tail: Vec<f32> = (1..=v).map(|i| i as f32).collect();
        let total: f32 = tail.iter().sum();
        let tail: Vec<f32> = tail.iter().map(|x| x / total).collect();
        let p = dense_from_top(&[(2, 0.5f32.ln()), (5, 0.3f32.ln())], v, Some(&tail));
        assert!((p.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert!((p[2] - 0.5).abs() < 1e-6 && (p[5] - 0.3).abs() < 1e-6);
        let rest: Vec<usize> = (0..v).filter(|i| *i != 2 && *i != 5).collect();
        let ratios: Vec<f64> = rest.iter().map(|&i| p[i] as f64 / tail[i] as f64).collect();
        for r in &ratios {
            assert!((r - ratios[0]).abs() < 1e-4 * ratios[0].abs());
        }
        assert!((rest.iter().map(|&i| p[i] as f64).sum::<f64>() - 0.2).abs() < 1e-5);
    }

    #[test]
    fn without_a_tail_the_rest_has_no_mass_and_outside_ids_are_dropped() {
        let p = dense_from_top(&[(1, 0.4f32.ln()), (2, 0.4f32.ln())], 6, None);
        assert!((p.iter().sum::<f32>() - 0.8).abs() < 1e-5);
        assert_eq!(p[0], 0.0);
        let q = dense_from_top(&[(1, 0.4f32.ln()), (99, 0.4f32.ln())], 6, None);
        assert!((q.iter().sum::<f32>() - 0.4).abs() < 1e-5);
    }

    #[test]
    fn authorities_and_schemes() {
        assert_eq!(split_authority("localhost:8080").unwrap(), ("localhost", 8080));
        assert_eq!(split_authority("127.0.0.1").unwrap(), ("127.0.0.1", 80));
        assert_eq!(split_authority("[::1]:9").unwrap(), ("::1", 9));
        assert!(split_authority("h:x").is_err());
        assert!(LlamaClient::new("https://example.org", 1, TIMEOUT).is_err());
        assert!(LlamaClient::new("127.0.0.1:9/base/", 1, TIMEOUT).is_ok());
    }
}

/// The client against a fake llama-server on a local port: a normal answer, a kept connection, one the server closed, a refused
/// connection, a slow server, an error status, an answer without probabilities, a chunked answer.
#[cfg(all(test, feature = "native"))]
mod server_tests {
    use super::*;
    use crate::Error;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    #[derive(Clone, Default)]
    struct Behaviour {
        /// the server closes the connection after each answer
        close_each: bool,
        /// the server sleeps this long before it answers
        delay: Duration,
        /// the status of every answer
        status: u16,
        /// the answer to a request for one token has no probabilities
        no_probs_first: bool,
        /// the answer has no probabilities at all
        no_probs: bool,
        /// the answer is chunked, and says it closes the connection
        chunked_close: bool,
        /// the answer is a completion (text and tokens with log-probabilities), and the server closes the connection after it
        completion: bool,
        /// the server never answers a request that has `id_slot` 1 (a correction), and notes when its connection closes
        hang_corrections: bool,
    }

    static CLOSED_BY_CLIENT: AtomicUsize = AtomicUsize::new(0);

    struct Fake {
        url: String,
        /// (request path, parsed body) of every request, in order
        seen: Arc<Mutex<Vec<(String, serde_json::Value)>>>,
        accepts: Arc<AtomicUsize>,
    }

    impl Fake {
        fn start(b: Behaviour) -> Fake {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let accepts = Arc::new(AtomicUsize::new(0));
            let (s2, a2) = (seen.clone(), accepts.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { break };
                    a2.fetch_add(1, Ordering::SeqCst);
                    let (b, s) = (b.clone(), s2.clone());
                    std::thread::spawn(move || serve(stream, b, s));
                }
            });
            Fake { url: format!("http://127.0.0.1:{port}"), seen, accepts }
        }

        fn requests(&self) -> Vec<(String, serde_json::Value)> {
            self.seen.lock().unwrap().clone()
        }
    }

    fn serve(stream: TcpStream, b: Behaviour, seen: Arc<Mutex<Vec<(String, serde_json::Value)>>>) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut length = 0usize;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim_end().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; length];
            if reader.read_exact(&mut body).is_err() {
                return;
            }
            let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let n_predict = json["n_predict"].as_u64().unwrap_or(1);
            let corr = json["id_slot"] == 1;
            seen.lock().unwrap().push((path, json));
            std::thread::sleep(b.delay);
            if b.status != 200 {
                let _ = writer.write_all(format!("HTTP/1.1 {} Busy\r\nContent-Length: 4\r\n\r\nbusy", b.status).as_bytes());
                return;
            }
            if b.completion || b.hang_corrections {
                if corr && b.hang_corrections {
                    // wait for the client to go away
                    writer.set_read_timeout(Some(Duration::from_secs(5))).ok();
                    let mut one = [0u8; 1];
                    let closed = matches!(reader.get_mut().read(&mut one), Ok(0) | Err(_));
                    if closed {
                        CLOSED_BY_CLIENT.fetch_add(1, Ordering::SeqCst);
                    }
                    return;
                }
                let a = r#"{"content":" I went to the store.","completion_probabilities":[{"id":1,"token":" I","logprob":-0.123456,"top_logprobs":[]},{"id":2,"token":" went","logprob":-0.00004,"top_logprobs":[]}]}"#;
                let out = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    a.len(),
                    a
                );
                let _ = writer.write_all(out.as_bytes());
                return;
            }
            let answer = if b.no_probs || (b.no_probs_first && n_predict == 1) {
                r#"{"content":"�","completion_probabilities":[{"content":"�"}]}"#.to_string()
            } else {
                r#"{"content":"a","completion_probabilities":[{"content":"a","top_logprobs":[{"id":7,"logprob":-0.6931471805599453},{"id":3,"logprob":-1.3862943611198906}]}]}"#.to_string()
            };
            let out = if b.chunked_close {
                let (x, y) = answer.split_at(answer.len() / 2);
                format!(
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n{:x}\r\n{}\r\n0\r\n\r\n",
                    x.len(),
                    x,
                    y.len(),
                    y
                )
            } else {
                format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", answer.len(), answer)
            };
            if writer.write_all(out.as_bytes()).is_err() || b.close_each || b.chunked_close {
                return;
            }
        }
    }

    fn client(url: &str) -> LlamaClient {
        LlamaClient::new(url, 2, Duration::from_secs(2)).unwrap()
    }

    fn probs(v: Vec<(u32, f32)>) -> (Vec<u32>, Vec<f32>) {
        v.into_iter().unzip()
    }

    #[test]
    fn a_normal_answer_and_the_body_sent() {
        let fake = Fake::start(Behaviour { status: 200, ..Default::default() });
        let mut c = client(&fake.url);
        let (ids, lp) = probs(c.top_logprobs(&[1, 2, 3]).unwrap());
        assert_eq!(ids, vec![7, 3]);
        assert!((lp[0].exp() - 0.5).abs() < 1e-6 && (lp[1].exp() - 0.25).abs() < 1e-6);
        let (path, body) = &fake.requests()[0];
        assert_eq!(path, "/completion");
        assert_eq!(body, &serde_json::json!({"prompt": [1, 2, 3], "n_predict": 1, "n_probs": 2, "temperature": 0, "cache_prompt": true}));
    }

    #[test]
    fn a_kept_connection_is_reused() {
        let fake = Fake::start(Behaviour { status: 200, ..Default::default() });
        let mut c = client(&fake.url);
        c.top_logprobs(&[1, 2]).unwrap();
        c.top_logprobs(&[1, 2, 3, 4]).unwrap();
        assert_eq!(fake.accepts.load(Ordering::SeqCst), 1);
        assert_eq!(fake.requests().len(), 2);
    }

    #[test]
    fn a_connection_the_server_closed_is_opened_again() {
        let fake = Fake::start(Behaviour { status: 200, close_each: true, ..Default::default() });
        let mut c = client(&fake.url);
        for i in 0..3 {
            assert_eq!(c.top_logprobs(&[i + 1]).unwrap().len(), 2);
        }
        assert_eq!(fake.requests().len(), 3);
        assert!(fake.accepts.load(Ordering::SeqCst) >= 2);
    }

    #[test]
    fn a_refused_connection_is_unavailable_at_once() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut c = LlamaClient::new(&format!("http://127.0.0.1:{port}"), 2, Duration::from_secs(5)).unwrap();
        let t = Instant::now();
        assert!(matches!(c.top_logprobs(&[1]), Err(Error::LlmUnavailable(_))));
        // The client's connect limit is 5 s: a refusal is at once on Linux and macOS, and after the system's own ~2 s retries on Windows.
        assert!(t.elapsed() < Duration::from_secs(if cfg!(windows) { 5 } else { 2 }), "{:?}", t.elapsed());
    }

    #[test]
    fn a_slow_server_times_out_once_and_is_not_asked_again() {
        let fake = Fake::start(Behaviour { status: 200, delay: Duration::from_millis(1500), ..Default::default() });
        let mut c = LlamaClient::new(&fake.url, 2, Duration::from_millis(200)).unwrap();
        let t = Instant::now();
        assert!(matches!(c.top_logprobs(&[1, 2, 3]), Err(Error::LlmUnavailable(_))));
        assert!(t.elapsed() < Duration::from_secs(1));
        assert_eq!(fake.requests().len(), 1);
    }

    #[test]
    fn an_error_status_is_unavailable_and_not_asked_again() {
        let fake = Fake::start(Behaviour { status: 503, ..Default::default() });
        let mut c = client(&fake.url);
        assert!(matches!(c.top_logprobs(&[1]), Err(Error::LlmUnavailable(_))));
        assert_eq!(fake.requests().len(), 1);
    }

    #[test]
    fn an_answer_without_probabilities_is_asked_again_with_two_tokens() {
        let fake = Fake::start(Behaviour { status: 200, no_probs_first: true, ..Default::default() });
        let mut c = client(&fake.url);
        let (ids, _) = probs(c.top_logprobs(&[1, 2, 3]).unwrap());
        assert_eq!(ids, vec![7, 3]);
        let reqs = fake.requests();
        assert_eq!(reqs.iter().map(|r| r.1["n_predict"].as_u64().unwrap()).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(reqs[0].1["prompt"], reqs[1].1["prompt"]);
    }

    #[test]
    fn an_answer_that_never_has_probabilities_is_an_llm_error() {
        let fake = Fake::start(Behaviour { status: 200, no_probs: true, ..Default::default() });
        let mut c = client(&fake.url);
        let e = c.top_logprobs(&[1]).unwrap_err();
        assert!(matches!(e, Error::Llm(_)), "{e:?}");
        assert_eq!(fake.requests().len(), 2);
    }

    #[test]
    fn a_chunked_answer_is_read_and_closes_the_connection() {
        let fake = Fake::start(Behaviour { status: 200, chunked_close: true, ..Default::default() });
        let mut c = client(&fake.url);
        assert_eq!(c.top_logprobs(&[1]).unwrap().len(), 2);
        assert_eq!(c.top_logprobs(&[1, 2]).unwrap().len(), 2);
        assert_eq!(fake.accepts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn an_empty_prompt_is_an_llm_error_and_nothing_is_sent() {
        let fake = Fake::start(Behaviour { status: 200, ..Default::default() });
        let mut c = client(&fake.url);
        assert!(matches!(c.top_logprobs(&[]), Err(Error::Llm(_))));
        assert!(fake.requests().is_empty());
    }

    #[test]
    fn a_base_path_is_kept() {
        let fake = Fake::start(Behaviour { status: 200, ..Default::default() });
        let addr = fake.url.trim_start_matches("http://");
        let mut c = LlamaClient::new(&format!("{addr}/llama/"), 2, Duration::from_secs(2)).unwrap();
        c.top_logprobs(&[1]).unwrap();
        assert_eq!(fake.requests()[0].0, "/llama/completion");
    }

    #[test]
    fn with_the_adapter_every_suggestion_says_scale_0_and_the_first_slot_and_without_it_nothing_is_added() {
        let fake = Fake::start(Behaviour { status: 200, ..Default::default() });
        let mut c = client(&fake.url).with_adapter(true);
        c.top_logprobs(&[1, 2, 3]).unwrap();
        let (_, body) = &fake.requests()[0];
        assert_eq!(body["lora"], serde_json::json!([{"id": 0, "scale": 0.0}]));
        assert_eq!(body["id_slot"], 0);
        let mut plain = client(&fake.url);
        plain.top_logprobs(&[1, 2, 3]).unwrap();
        let (_, body) = &fake.requests()[1];
        assert!(body.get("lora").is_none() && body.get("id_slot").is_none());
    }

    #[test]
    fn a_completion_asks_with_the_adapter_on_in_the_second_slot_and_gives_the_text_and_the_log_probabilities() {
        let fake = Fake::start(Behaviour { status: 200, completion: true, ..Default::default() });
        let mut c = client(&fake.url).with_adapter(true);
        let got = c.complete("Text: i went\nCorrected:", 40, None).unwrap();
        assert_eq!(got.content, " I went to the store.");
        assert_eq!(got.tokens.iter().map(|t| (t.text.as_str(), t.lp)).collect::<Vec<_>>(), [(" I", -0.1235), (" went", -0.0)]);
        let (path, body) = &fake.requests()[0];
        assert_eq!(path, "/completion");
        assert_eq!(body["prompt"], "Text: i went\nCorrected:");
        assert_eq!((body["n_predict"].clone(), body["temperature"].clone(), body["top_k"].clone()), (40.into(), 0.into(), 1.into()));
        assert_eq!(body["stop"], serde_json::json!(["\n"]));
        assert_eq!(body["lora"], serde_json::json!([{"id": 0, "scale": 1.0}]));
        assert_eq!(body["id_slot"], 1);
        // a model without the adapter says so, and nothing is sent
        let before = fake.requests().len();
        let mut plain = client(&fake.url);
        assert!(matches!(plain.complete("x", 4, None), Err(crate::Error::LlmUnavailable(_))));
        assert_eq!(fake.requests().len(), before);
    }

    #[test]
    fn a_completion_that_is_given_up_closes_its_connection_at_once() {
        let fake = Fake::start(Behaviour { status: 200, hang_corrections: true, ..Default::default() });
        let mut c = client(&fake.url).with_adapter(true);
        let t0 = Instant::now();
        let flag = AtomicBool::new(false);
        let stopper = std::thread::scope(|sc| {
            sc.spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                flag.store(true, Ordering::SeqCst);
            });
            c.complete("Text: x\nCorrected:", 20, Some(&|| flag.load(Ordering::SeqCst)))
        });
        assert!(matches!(stopper, Err(crate::Error::Cancelled)));
        assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
        let seen = Instant::now();
        while CLOSED_BY_CLIENT.load(Ordering::SeqCst) == 0 && seen.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(CLOSED_BY_CLIENT.load(Ordering::SeqCst), 1, "the server saw the connection close");
    }
}
