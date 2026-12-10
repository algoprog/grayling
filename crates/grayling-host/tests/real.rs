//! The program with the real models, through its socket, against the Python engine's answers. NOT in the normal run: it needs the
//! models (about 1.1 GB, linked from an earlier Hydor's cache by `grayling setup`, or downloaded) and llama.cpp.
//!
//! ```text
//! export GRAYLING_REAL_HOME=/tmp/gray-real-home             # a folder in /tmp, never the real data folder
//! export GRAYLING_REAL_JSON=<dev/real/real.json>            # made by tools/golden/real.py
//! export GRAYLING_LLAMA_SERVER=<a llama-server>             # (read only)
//! GRAYLING_HOME=$GRAYLING_REAL_HOME HF_ENDPOINT=http://127.0.0.1:9 target/release/grayling setup   # links, downloads nothing
//! GRAYLING_REAL_N=300 cargo test -p grayling-host --release --test real -- --nocapture
//! ```
//!
//! It starts `grayling serve` itself and ends it, and llama-server, by pid with SIGKILL. What it says (on stderr): the differences from
//! the Python's answers, the time of a request as this client sees it (p50, p90), the memory of the host and of llama-server (anonymous
//! and file-backed) loaded and at idle after unloading, two clients at once, and llama-server killed with -9 and coming back.
#![cfg(target_os = "linux")]

mod common;

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use grayling_host::memory::rss_parts_mb;
use grayling_protocol::client::Client;
use grayling_protocol::messages::*;
use grayling_protocol::paths::Paths;
use serde_json::Value;

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

fn kill9(pid: u32) {
    #[allow(unsafe_code)]
    // SAFETY: SIGKILL to a process this test started (by the pids the host reports for itself and its language model server).
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

fn pctl(v: &mut [f64], q: f64) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() as f64 * q) as usize).min(v.len() - 1)]
}

/// The differences of an answer from the Python's: (field, want, got).
fn differences(want: &Value, got: &Answer) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    let s = |k: &str| want[k].as_str().unwrap_or("").to_string();
    if s("word") != got.word {
        out.push(("word", s("word"), got.word.clone()));
    }
    if s("next") != got.next {
        out.push(("next", s("next"), got.next.clone()));
    }
    for (k, w, g) in
        [("show", want["show"].as_bool().unwrap(), got.show), ("show_next", want["show_next"].as_bool().unwrap(), got.show_next)]
    {
        if w != g {
            out.push((if k == "show" { "show" } else { "show_next" }, w.to_string(), g.to_string()));
        }
    }
    let plan = serde_json::to_value(got.plan).unwrap();
    if want["plan"] != plan {
        out.push(("plan", want["plan"].to_string(), plan.to_string()));
    }
    if want.get("lang").and_then(Value::as_str) != got.lang.as_deref() {
        out.push(("lang", want["lang"].to_string(), format!("{:?}", got.lang)));
    }
    for (k, g) in [("conf", got.conf), ("conf_next", got.conf_next)] {
        let w = want[k].as_f64().unwrap();
        if (w - g).abs() > 5e-3 {
            out.push((if k == "conf" { "conf" } else { "conf_next" }, w.to_string(), g.to_string()));
        }
    }
    match (want.get("fix"), &got.fix) {
        (None, None) => {}
        (Some(w), Some(g))
            if w["typed"] == g.typed.as_str() && w["word"] == g.word.as_str() && w["back"].as_u64() == Some(g.back as u64) => {}
        (w, g) => out.push(("fix", format!("{w:?}"), format!("{g:?}"))),
    }
    out
}

struct Host {
    child: std::process::Child,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn mem(label: &str, pid: Option<u32>) {
    match pid.and_then(|p| rss_parts_mb(p).map(|m| (p, m))) {
        Some((p, (anon, file))) => eprintln!("  {label}: pid {p}: {anon} MB anonymous + {file} MB file-backed"),
        None => eprintln!("  {label}: not running"),
    }
}

#[test]
fn real_models_through_the_socket() {
    let (Some(json), Some(home)) = (env("GRAYLING_REAL_JSON"), env("GRAYLING_REAL_HOME")) else {
        eprintln!("skipped: GRAYLING_REAL_JSON and GRAYLING_REAL_HOME are not set");
        return;
    };
    let home = PathBuf::from(home);
    assert!(home.starts_with("/tmp/") && home.is_dir(), "GRAYLING_REAL_HOME must be a folder in /tmp (never the real data folder)");
    let n: usize = env("GRAYLING_REAL_N").and_then(|v| v.parse().ok()).unwrap_or(300);
    let g: Value = serde_json::from_str(&std::fs::read_to_string(json).unwrap()).unwrap();
    let requests: Vec<SuggestRequest> =
        g["requests"].as_array().unwrap().iter().take(n).map(|r| serde_json::from_value(r.clone()).unwrap()).collect();
    let run =
        g["runs"].as_array().unwrap().iter().find(|r| r["name"] == "both" && r["word_conf"] == "marg").expect("the run with both models");
    let want: Vec<Value> = run["answers"].as_array().unwrap().iter().take(n).cloned().collect();
    let session = &g["session"];
    let texts: Vec<String> = session["texts"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
    let own: Vec<bool> = session["own"].as_array().unwrap().iter().map(|t| t.as_bool().unwrap()).collect();
    let sid = session["id"].as_str().unwrap().to_string();

    let paths = Paths::for_home(&home).unwrap();
    let _end = Cleanup(paths.clone());
    // The waits are short so that the unloading at idle can be seen; nothing here is the default.
    let child = Command::new(BIN)
        .arg("serve")
        .env("GRAYLING_HOME", &home)
        .env("GRAYLING_TEST_TIMINGS", "worker_idle=6000,llama_idle=9000,idle_exit=3600000,llm_retry=2000")
        .env("HF_ENDPOINT", "http://127.0.0.1:9")
        .env("GRAYLING_RETRY_MS", "")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _host = Host { child };
    let c =
        Arc::new(until(Duration::from_secs(20), || Client::connect(&opts(&paths, "real-test"), |_| {}).ok()).expect("the host started"));

    // Ready: set up (linked, nothing downloaded), the engine loaded, and the language model up.
    let t0 = Instant::now();
    let st = c.warm().unwrap().status;
    assert_eq!(st.state, State::Ready, "{:?}", st.detail);
    let up = until(Duration::from_secs(240), || {
        let s = c.state().unwrap().status;
        assert_ne!(s.state, State::Failed, "{:?}", s.detail);
        (s.llm.state == LlmState::Ready).then_some(s)
    })
    .expect("the language model came up");
    eprintln!(
        "ready: engine loaded and language model up {:.1} s after the first warm (model: {})",
        t0.elapsed().as_secs_f64(),
        up.model.kind
    );
    c.session(&SessionFeed { session: sid.clone(), texts, own: Some(own) }).unwrap();

    // The requests, one after another, as a text box sends them.
    let mut times = Vec::new();
    let (mut differ, mut word_differ, mut none) = (0, 0, 0);
    for (i, (req, w)) in requests.iter().zip(&want).enumerate() {
        let t = Instant::now();
        let r = c.suggest(req).unwrap();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        match r {
            Suggestion::Answer(a) => {
                let d = differences(w, &a);
                if !d.is_empty() {
                    differ += 1;
                    word_differ += d.iter().any(|x| matches!(x.0, "word" | "next" | "fix")) as usize;
                    for (k, wv, gv) in d {
                        eprintln!("  #{i} {:?}: {k}: python {wv}, rust {gv}", req.text);
                    }
                }
            }
            Suggestion::None(why) => {
                none += 1;
                eprintln!("  #{i}: no answer: {why}");
            }
        }
    }
    let (p50, p90) = (pctl(&mut times.clone(), 0.5), pctl(&mut times.clone(), 0.9));
    eprintln!(
        "{} requests: {differ} differ in some field, {word_differ} in a word, {none} unanswered; this client saw p50 {p50:.1} ms, p90 {p90:.1} ms",
        times.len()
    );
    let info = c.info().unwrap();
    eprintln!("memory, loaded and used:");
    mem("host", Some(info.pid));
    mem("llama-server", info.llama_pid);
    let server_side = c.state().unwrap().status.stats.unwrap();
    eprintln!(
        "  the host's own timing: p50 {:?} ms, p90 {:?} ms over {} requests",
        server_side.p50_ms, server_side.p90_ms, server_side.requests
    );
    assert_eq!(none, 0);
    assert_eq!(word_differ, 0, "the words are the Python's");

    // Two clients at once: both get the right words for their own requests (the host does one at a time, in order).
    let (a, b) = {
        let (c1, c2) = (Arc::new(client(&paths, "real-a")), Arc::new(client(&paths, "real-b")));
        let reqs = Arc::new(requests.clone());
        let wants = Arc::new(want.clone());
        let go = |c: Arc<Client>, offset: usize| {
            let (reqs, wants) = (reqs.clone(), wants.clone());
            std::thread::spawn(move || {
                let (mut times, mut bad) = (Vec::new(), 0);
                for k in 0..60 {
                    let i = (offset + k) % reqs.len();
                    let mut r = reqs[i].clone();
                    r.tab = Some(format!("tab-{offset}"));
                    let t = Instant::now();
                    if let Suggestion::Answer(a) = c.suggest(&r).unwrap() {
                        bad += differences(&wants[i], &a).iter().any(|x| matches!(x.0, "word" | "next" | "fix")) as usize;
                    } else {
                        bad += 1;
                    }
                    times.push(t.elapsed().as_secs_f64() * 1000.0);
                }
                (times, bad)
            })
        };
        let (h1, h2) = (go(c1, 0), go(c2, 100));
        (h1.join().unwrap(), h2.join().unwrap())
    };
    for (name, (mut t, bad)) in [("a", a), ("b", b)] {
        eprintln!(
            "two clients at once: client {name}: {bad} of 60 differ in a word or were dropped; p50 {:.1} ms, p90 {:.1} ms",
            pctl(&mut t.clone(), 0.5),
            pctl(&mut t, 0.9)
        );
    }

    // llama-server killed with -9: the engine goes on with the small model alone, and the server comes back.
    let old = c.info().unwrap().llama_pid.expect("llama-server runs");
    kill9(old);
    let t = Instant::now();
    let mut answers_meanwhile = 0;
    let back = until(Duration::from_secs(120), || {
        // (A request now and then starts it again, as typing does.)
        if let Ok(Suggestion::Answer(_)) = c.suggest(&requests[0]) {
            answers_meanwhile += 1;
        }
        let i = c.info().unwrap();
        let s = c.state().unwrap().status;
        (i.llama_pid.is_some_and(|p| p != old) && s.llm.state == LlmState::Ready).then_some(i.llama_pid)
    });
    eprintln!(
        "llama-server killed with -9 (pid {old}): back as pid {:?} after {:.1} s, {answers_meanwhile} suggestions answered meanwhile",
        back.flatten(),
        t.elapsed().as_secs_f64()
    );
    assert!(back.is_some(), "llama-server did not come back");

    // Idle: the models are given back after the idle times (6 s and 9 s here).
    let t = Instant::now();
    let gone = until(Duration::from_secs(60), || {
        let i = c.info().unwrap();
        (i.llama_pid.is_none()).then_some(i)
    });
    eprintln!("idle: llama-server ended {:.1} s after the last request: {}", t.elapsed().as_secs_f64(), gone.is_some());
    std::thread::sleep(Duration::from_secs(2));
    let info = c.info().unwrap();
    eprintln!("memory at idle, after unloading:");
    mem("host", Some(info.pid));
    mem("llama-server", info.llama_pid);
    let s = c.state().unwrap().status;
    eprintln!("  status then: {:?} / language model {:?} ({})", s.state, s.llm.state, s.llm.detail.unwrap_or_default());
    // It wakes again at the next request.
    let t = Instant::now();
    let answer = until(Duration::from_secs(60), || match c.suggest(&requests[1]).unwrap() {
        Suggestion::Answer(a) => Some(a),
        _ => None,
    });
    eprintln!("woken by a request: answered after {:.1} s: {}", t.elapsed().as_secs_f64(), answer.is_some());
    assert!(answer.is_some());
    // Ended by pid with SIGKILL (the guards do the host; llama-server is its child).
    let info = c.info().unwrap();
    if let Some(p) = info.llama_pid {
        kill9(p);
    }
    kill9(info.pid);
}
