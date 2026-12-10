//! `grayling http` against a host: the token, the Host and Origin checks, the routes, 204, and that a request is cancelled when its
//! connection closes.

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use common::*;
use grayling_host::http::{Config, Http, serve};
use grayling_host::testing::Fakes;
use serde_json::{Value, json};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";

/// The server on a thread of its own, on a free port; ended with the guard.
struct Server {
    port: u16,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    fn start(paths: &grayling_protocol::paths::Paths, token: Option<&str>, origin: Option<&str>) -> Server {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.set_nonblocking(true).unwrap();
        let port = l.local_addr().unwrap().port();
        let http =
            Http::with_options(Config { port, token: token.map(String::from), origin: origin.map(String::from) }, opts(paths, "http"));
        let (stop, rx) = tokio::sync::oneshot::channel();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(async move {
                let l = tokio::net::TcpListener::from_std(l).unwrap();
                tokio::select! { _ = serve(http, l) => {}, _ = rx => {} }
            });
        });
        Server { port, stop: Some(stop), thread: Some(thread) }
    }

    fn connect(&self) -> TcpStream {
        let s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s
    }

    /// One request on a new connection: (status, headers lower-cased, body).
    fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) -> (u16, Vec<(String, String)>, String) {
        let mut s = self.connect();
        self.send(&mut s, method, path, headers, body);
        read_response(&mut s)
    }

    fn send(&self, s: &mut TcpStream, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) {
        let mut r = format!("{method} {path} HTTP/1.1\r\n");
        if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
            r += &format!("Host: 127.0.0.1:{}\r\n", self.port);
        }
        for (k, v) in headers {
            r += &format!("{k}: {v}\r\n");
        }
        if let Some(b) = body {
            r += &format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len());
        }
        r += "\r\n";
        r += body.unwrap_or("");
        s.write_all(r.as_bytes()).unwrap();
    }

    fn authed(&self, method: &str, path: &str, body: Option<&str>) -> (u16, Vec<(String, String)>, String) {
        self.call(method, path, &[("Authorization", &format!("Bearer {TOKEN}"))], body)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stop.take().map(|s| s.send(()));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn read_response(s: &mut TcpStream) -> (u16, Vec<(String, String)>, String) {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        if s.read(&mut byte).unwrap() == 0 {
            break;
        }
        buf.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = head.split("\r\n");
    let status: u16 = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    let headers: Vec<(String, String)> =
        lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    let len = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse::<usize>().ok()).unwrap_or(0);
    let mut body = vec![0u8; len];
    s.read_exact(&mut body).unwrap();
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

fn header<'a>(h: &'a [(String, String)], k: &str) -> Option<&'a str> {
    h.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

#[test]
fn the_token_the_host_header_and_the_origin_are_checked_before_anything_else() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let srv = Server::start(&host.paths, Some(TOKEN), None);
    let (st, hd, body) = srv.call("GET", "/v1/state", &[], None);
    assert_eq!(st, 401);
    assert_eq!(header(&hd, "www-authenticate"), Some("Bearer"));
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["error"]["code"], "token");
    assert_eq!(srv.call("GET", "/v1/state", &[("Authorization", "Bearer wrong")], None).0, 401);
    assert_eq!(srv.authed("GET", "/v1/state", None).0, 200);
    // A name of someone else's for this port (DNS rebinding): refused, with the right token too.
    let h2 = [("Host", "attacker.example:80"), ("Authorization", &format!("Bearer {TOKEN}"))];
    assert_eq!(srv.call("GET", "/v1/state", &h2, None).0, 403);
    let h3 = [("Host", "localhost"), ("Authorization", &format!("Bearer {TOKEN}"))];
    assert_eq!(srv.call("GET", "/v1/state", &h3, None).0, 403, "without the port");
    let h4 = [("Host", &format!("localhost:{}", srv.port)[..]), ("Authorization", &format!("Bearer {TOKEN}")[..])];
    assert_eq!(srv.call("GET", "/v1/state", &h4, None).0, 200);
    // A web page's request is refused when no origin was named, and has no CORS headers anyway.
    let h5 = [("Origin", "https://evil.example"), ("Authorization", &format!("Bearer {TOKEN}"))];
    let (st, hd, _) = srv.call("POST", "/v1/suggest", &h5, Some("{}"));
    assert_eq!(st, 403);
    assert!(header(&hd, "access-control-allow-origin").is_none());
    assert_eq!(srv.call("OPTIONS", "/v1/suggest", &[], None).0, 405);
    // The description needs no token.
    let (st, _, body) = srv.call("GET", "/v1/openapi.json", &[], None);
    assert_eq!(st, 200);
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["openapi"], "3.0.3");
    assert_eq!(srv.authed("GET", "/v1/nothing", None).0, 404);
}

#[test]
fn without_a_token_and_with_an_origin_a_page_of_that_origin_may_read() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let srv = Server::start(&host.paths, None, Some("https://app.example"));
    assert_eq!(srv.call("GET", "/v1/state", &[], None).0, 200);
    let (st, hd, _) =
        srv.call("OPTIONS", "/v1/suggest", &[("Origin", "https://app.example"), ("Access-Control-Request-Method", "POST")], None);
    assert_eq!(st, 204);
    assert_eq!(header(&hd, "access-control-allow-origin"), Some("https://app.example"));
    assert!(header(&hd, "access-control-allow-headers").is_some_and(|v| v.contains("Authorization")));
    let (st, hd, _) = srv.call("GET", "/v1/state", &[("Origin", "https://app.example")], None);
    assert_eq!((st, header(&hd, "access-control-allow-origin")), (200, Some("https://app.example")));
    assert_eq!(srv.call("GET", "/v1/state", &[("Origin", "https://other.example")], None).0, 403);
}

#[test]
fn the_routes_speak_for_the_host() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    wait_loaded(&client(&host.paths, "t"), &host);
    let srv = Server::start(&host.paths, Some(TOKEN), None);
    // The suggestion: 200 with the answer; a bad body is 400; the wrong method 405.
    let (st, hd, body) = srv.authed("POST", "/v1/suggest", Some(r#"{"text": "Dear Anna, I hope you are we", "tab": "t1"}"#));
    assert_eq!(st, 200, "{body}");
    assert_eq!(header(&hd, "content-type"), Some("application/json"));
    let a: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(a["word"], "ans:Dear Anna, I hope you are we");
    assert_eq!(a["show"], true);
    assert_eq!(srv.authed("POST", "/v1/suggest", Some("[1,2]")).0, 400);
    assert_eq!(srv.authed("POST", "/v1/suggest", Some("not json")).0, 400);
    assert_eq!(srv.authed("GET", "/v1/suggest", None).0, 405);
    // The state, settings (checked by the host), warm, usage, keep, session.
    let (st, _, body) = srv.authed("GET", "/v1/state", None);
    let state: Value = serde_json::from_str(&body).unwrap();
    assert_eq!((st, state["settings"]["threads"].clone(), state["status"]["state"].clone()), (200, json!(0), json!("ready")));
    let (st, _, body) = srv.authed("PUT", "/v1/settings", Some(r#"{"threads": 3, "llm": "off"}"#));
    assert_eq!(st, 200);
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["settings"]["threads"], 3);
    let (st, _, body) = srv.authed("PUT", "/v1/settings", Some(r#"{"threads": 99}"#));
    assert_eq!(st, 400);
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["error"]["code"], "bad");
    assert_eq!(srv.authed("PUT", "/v1/settings", Some(r#"{"settings": {"threads": 4}}"#)).0, 200);
    assert_eq!(host.service.settings().threads, 4);
    assert_eq!(srv.authed("POST", "/v1/warm", None).0, 200);
    assert_eq!(srv.authed("POST", "/v1/retry", None).0, 200);
    assert_eq!(srv.authed("GET", "/v1/retry", None).0, 405);
    assert_eq!(srv.authed("PUT", "/v1/settings", Some(r#"{"mirror": "http://nope"}"#)).0, 400);
    let (st, _, body) = srv.authed("PUT", "/v1/settings", Some(r#"{"mirror": "https://hf-mirror.com"}"#));
    assert_eq!((st, serde_json::from_str::<Value>(&body).unwrap()["settings"]["mirror"].clone()), (200, json!("https://hf-mirror.com")));
    let (st, _, body) = srv.authed("POST", "/v1/usage", Some(r#"{"counts": {"shown": 7}}"#));
    assert_eq!((st, serde_json::from_str::<Value>(&body).unwrap()["usage"]["total"]["shown"].clone()), (200, json!(7)));
    assert_eq!(srv.authed("POST", "/v1/usage", Some(r#"{"counts": {"nope": 7}}"#)).0, 400);
    let (st, _, body) = srv.authed("POST", "/v1/keep", Some(r#"{"word": "teh"}"#));
    assert_eq!((st, serde_json::from_str::<Value>(&body).unwrap()["kept"].clone()), (200, json!(1)));
    assert_eq!(srv.authed("POST", "/v1/keep", Some(r#"{"word": "two words"}"#)).0, 400);
    assert_eq!(srv.authed("POST", "/v1/session", Some(r#"{"session": "s", "texts": ["a", "b"]}"#)).0, 200);
    assert!(fakes.script.wait_for("session:http::s:2", Duration::from_secs(5)).is_some(), "{:?}", fakes.script.log());
    // A body that is chunked is not taken; a post without a body is an empty one.
    let mut s = srv.connect();
    s.write_all(
        format!(
            "POST /v1/keep HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {TOKEN}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
            srv.port
        )
        .as_bytes(),
    )
    .unwrap();
    assert_eq!(read_response(&mut s).0, 501);
    let mut s = srv.connect();
    s.write_all(format!("POST /v1/keep HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {TOKEN}\r\n\r\n", srv.port).as_bytes())
        .unwrap();
    assert_eq!(read_response(&mut s).0, 400, "no word to keep");
}

#[test]
fn a_connection_is_kept_for_the_next_request() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    wait_loaded(&client(&host.paths, "t"), &host);
    let srv = Server::start(&host.paths, None, None);
    let mut s = srv.connect();
    for i in 0..3 {
        srv.send(&mut s, "POST", "/v1/suggest", &[], Some(&json!({"text": format!("t{i}")}).to_string()));
        let (st, hd, body) = read_response(&mut s);
        assert_eq!(st, 200);
        assert_eq!(header(&hd, "connection"), Some("keep-alive"));
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["word"], format!("ans:t{i}"));
    }
    srv.send(&mut s, "GET", "/v1/state", &[("Connection", "close")], None);
    let (st, hd, _) = read_response(&mut s);
    assert_eq!((st, header(&hd, "connection")), (200, Some("close")));
}

#[test]
fn no_answer_is_204_and_says_why() {
    let h = home();
    let fakes = Fakes::new();
    let host = grayling_host::testing::TestHost::start_off(h.path(), "0.1.0", quiet(), fakes.parts(), true).unwrap();
    let srv = Server::start(&host.paths, None, None);
    let (st, hd, body) = srv.call("POST", "/v1/suggest", &[], Some(r#"{"text": "hello"}"#));
    assert_eq!((st, header(&hd, "grayling-none"), body.as_str()), (204, Some("off"), ""));
}

#[test]
fn a_request_is_cancelled_when_its_connection_closes() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|_| Duration::from_secs(30));
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let srv = Server::start(&host.paths, None, None);
    let mut s = srv.connect();
    srv.send(&mut s, "POST", "/v1/suggest", &[], Some(r#"{"text": "slow one"}"#));
    assert!(fakes.script.wait_for("suggest:slow one", Duration::from_secs(5)).is_some());
    let t0 = std::time::Instant::now();
    drop(s);
    assert!(fakes.script.wait_for("cancelled:slow one", Duration::from_secs(5)).is_some(), "{:?}", fakes.script.log());
    assert!(t0.elapsed() < Duration::from_secs(3));
    // The engine is free for the next request.
    fakes.script.set_delay(|_| Duration::from_millis(1));
    assert_eq!(srv.call("POST", "/v1/suggest", &[], Some(r#"{"text": "next"}"#)).0, 200);
}

#[cfg(unix)]
#[test]
fn the_command_prints_its_token_keeps_it_and_serves_the_fake_brain() {
    use std::io::BufRead;
    use std::os::unix::fs::PermissionsExt;
    let h = home();
    let paths = grayling_protocol::paths::Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    /// The program, ended with SIGKILL when the test ends however it ends (a child that outlives a failed test holds cargo's pipes).
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let run = |extra: &[&str]| {
        let mut c = std::process::Command::new(BIN)
            .args(["http", "--port", "0"])
            .args(extra)
            .env("GRAYLING_HOME", h.path())
            .env("GRAYLING_FAKE", "1")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = std::io::BufReader::new(c.stdout.take().unwrap()).lines();
        let first = lines.next().unwrap().unwrap();
        let second = lines.next().unwrap().unwrap();
        (Child(c), first, second)
    };
    let (_c, first, second) = run(&[]);
    let port: u16 = first.rsplit(':').next().unwrap().parse().unwrap();
    let token = second.strip_prefix("token: ").unwrap().to_string();
    assert_eq!(token.len(), 64);
    let file = h.path().join("http-token");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), token);
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let call = |auth: Option<&str>, body: &str| {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let a = auth.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
        write!(s, "POST /v1/suggest HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{a}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        read_response(&mut s)
    };
    assert_eq!(call(None, "{}").0, 401);
    // The fake brain needs no set-up: it is loaded by the first request, which is answered `starting` (204).
    let (mut st, mut body) = (0, String::new());
    for _ in 0..100 {
        (st, _, body) = call(Some(&token), r#"{"text": "I will definately tha"}"#);
        if st != 204 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(st, 200, "{body}");
    let a: Value = serde_json::from_str(&body).unwrap();
    assert_eq!((a["word"].clone(), a["next"].clone()), (json!("nks"), json!(" for")));
    let (st, _, body) = call(Some(&token), r#"{"text": "I will definately ", "fix": true}"#);
    assert_eq!(st, 200, "{body}");
    let a: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        (a["fix"]["typed"].clone(), a["fix"]["word"].clone(), a["fix"]["back"].clone()),
        (json!("definately"), json!("definitely"), json!(11))
    );
    // Run again: the token is the one that was kept; and --no-token says so.
    let (_c2, _, second) = run(&[]);
    assert_eq!(second, format!("token: {token}"));
    let (_c3, _, second) = run(&["--no-token"]);
    assert!(second.starts_with("no token"), "{second}");
}

#[test]
fn a_correction_is_200_or_204_and_is_cancelled_when_its_connection_closes() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    wait_loaded(&client(&host.paths, "t"), &host);
    let srv = Server::start(&host.paths, Some(TOKEN), None);
    let (st, hd, body) = srv.authed("POST", "/v1/correct", Some(r#"{"text": "i went to teh store.", "tab": "k"}"#));
    assert_eq!(st, 200, "{body}");
    assert_eq!(header(&hd, "content-type"), Some("application/json"));
    let a: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(a["text"], "I went to the store.");
    assert_eq!(a["edits"][0], json!({"start": 0, "end": 1, "replacement": "I", "kind": "case"}));
    let (st, hd, body) = srv.authed("POST", "/v1/correct", Some(r#"{"text": "Nothing wrong here."}"#));
    assert_eq!((st, header(&hd, "grayling-none"), body.as_str()), (204, Some("nothing to fix"), ""));
    let (st, _, body) = srv.authed("POST", "/v1/correct", Some(r#"{"text": "That is very good.", "mode": "improve"}"#));
    assert_eq!((st, serde_json::from_str::<Value>(&body).unwrap()["text"].clone()), (200, json!("That is great.")));
    assert_eq!(srv.authed("POST", "/v1/correct", Some(r#"{"text": "x", "mode": "shout"}"#)).0, 400);
    assert_eq!(srv.authed("POST", "/v1/correct", Some("not json")).0, 400);
    assert_eq!(srv.authed("GET", "/v1/correct", None).0, 405);
    assert_eq!(srv.call("POST", "/v1/correct", &[], Some(r#"{"text": "teh"}"#)).0, 401);
    // The description names it.
    let (st, _, body) = srv.call("GET", "/v1/openapi.json", &[], None);
    assert!(st == 200 && body.contains("/v1/correct"));
    // A correction that is being decoded is stopped when the connection closes.
    fakes.script.set_delay(|_| Duration::from_secs(30));
    let mut s = srv.connect();
    srv.send(&mut s, "POST", "/v1/correct", &[("Authorization", &format!("Bearer {TOKEN}"))], Some(r#"{"text": "teh slow one"}"#));
    assert!(fakes.script.wait_for("correct:teh slow one", Duration::from_secs(5)).is_some());
    drop(s);
    assert!(fakes.script.wait_for("correct-cancelled:teh slow one", Duration::from_secs(5)).is_some(), "{:?}", fakes.script.log());
}
