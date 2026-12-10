//! `grayling fetch` as a process: a plan in, progress out, and it ends when its parent does.

mod common;
use common::*;
use grayling_fetch::{Phase, Plan, PlanFile, Progress, Unpack};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_grayling-fetch");

struct Run {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
}

fn start(plan: &Plan) -> Run {
    let mut child = Command::new(BIN).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "{}", serde_json::to_string(plan).unwrap()).unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, lines) = channel();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    Run { child, stdin: Some(stdin), lines }
}

impl Run {
    /// Every line up to the end of its output.
    fn all(&mut self) -> Vec<Progress> {
        let mut v = vec![];
        while let Ok(l) = self.lines.recv_timeout(Duration::from_secs(20)) {
            v.push(Progress::parse(&l).unwrap_or_else(|e| panic!("{l}: {e}")));
        }
        v
    }
    fn wait(&mut self, secs: u64) -> Option<i32> {
        let until = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < until {
            if let Some(s) = self.child.try_wait().unwrap() {
                return s.code();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn pf(url: String, dest: &Path, body: &[u8]) -> PlanFile {
    PlanFile { url, dest: dest.to_string_lossy().into_owned(), bytes: Some(body.len() as u64), sha256: Some(sha(body)), unpack: None }
}

#[test]
fn a_plan_runs_and_ends_with_done() {
    let (a, b) = (data(150_000, 1), data(20_000, 2));
    let s = Server::start(&[("/a", Route::File(a.clone())), ("/b", Route::File(b.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let plan = Plan {
        files: vec![pf(s.url("/a"), &d.path().join("x/a.bin"), &a), pf(s.url("/b"), &d.path().join("b.bin"), &b)],
        stall_secs: 10,
        retry_ms: Some(vec![]),
    };
    let mut r = start(&plan);
    let lines = r.all();
    assert_eq!(r.wait(5), Some(0));
    assert_eq!(lines.last(), Some(&Progress::Done { done: true }));
    let key = d.path().join("x/a.bin").to_string_lossy().into_owned();
    assert!(
        lines.iter().any(
            |l| matches!(l, Progress::File { file, done, total, phase: None } if *file == key && *done == 150_000 && *total == 150_000)
        ),
        "{lines:?}"
    );
    assert!(lines.iter().any(|l| matches!(l, Progress::File { phase: Some(Phase::Check), .. })));
    assert_eq!(fs::read(d.path().join("x/a.bin")).unwrap(), a);
    assert_eq!(fs::read(d.path().join("b.bin")).unwrap(), b);
    drop(r.stdin.take());
}

#[test]
fn a_failure_is_the_last_line_and_the_exit_code_says_so() {
    let s = Server::start(&[]);
    let d = tempfile::tempdir().unwrap();
    let plan = Plan {
        files: vec![PlanFile { url: s.url("/nothing"), dest: d.path().join("f").to_string_lossy().into_owned(), ..Default::default() }],
        stall_secs: 5,
        retry_ms: Some(vec![]),
    };
    let mut r = start(&plan);
    let lines = r.all();
    assert!(matches!(lines.last(), Some(Progress::Error { error }) if error.contains("404")), "{lines:?}");
    assert_eq!(r.wait(5), Some(1));
}

#[test]
fn a_plan_it_does_not_understand_is_refused() {
    for line in [
        "not json",
        "{}",
        r#"{"files":[]}"#,
        r#"{"files":[{"url":"http://example.com/x","dest":"/tmp/x"}]}"#,
        r#"{"files":[{"url":"https://example.com/x","dest":""}]}"#,
    ] {
        let mut child = Command::new(BIN).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        writeln!(child.stdin.take().unwrap(), "{line}").unwrap();
        let out = std::io::read_to_string(child.stdout.take().unwrap()).unwrap();
        let st = child.wait().unwrap();
        assert_eq!(st.code(), Some(2), "{line}: {out}");
        assert!(matches!(Progress::parse(out.trim()), Ok(Progress::Error { .. })), "{line}: {out}");
    }
}

#[test]
fn a_plan_without_a_newline_is_all_there_is_and_runs_through() {
    let body = data(5_000, 3);
    let s = Server::start(&[("/a", Route::File(body.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let plan = Plan { files: vec![pf(s.url("/a"), &d.path().join("a"), &body)], stall_secs: 5, retry_ms: Some(vec![]) };
    let mut child = Command::new(BIN).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    {
        let mut si = child.stdin.take().unwrap();
        si.write_all(serde_json::to_string(&plan).unwrap().as_bytes()).unwrap();
    } // closed, with no newline
    let out = std::io::read_to_string(child.stdout.take().unwrap()).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(0), "{out}");
    assert!(out.trim_end().ends_with(r#"{"done":true}"#));
    assert_eq!(fs::read(d.path().join("a")).unwrap(), body);
}

#[test]
fn it_ends_when_its_stdin_closes_and_keeps_the_part() {
    let body = data(400_000, 4);
    let s = Server::start(&[("/a", Route::Slow { body: body.clone(), chunk: 10_000, ms: 100 })]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("a");
    let mut r = start(&Plan { files: vec![pf(s.url("/a"), &dest, &body)], stall_secs: 30, retry_ms: Some(vec![]) });
    r.lines.recv_timeout(Duration::from_secs(10)).expect("it is downloading");
    // Some of it is on the disk (the first line can come before the first bytes do).
    let there = || fs::metadata(format!("{}.part", dest.display())).is_ok_and(|m| m.len() > 0);
    let t = Instant::now();
    while !there() && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let t = Instant::now();
    drop(r.stdin.take()); // what a host does when it is asked to stop, or when it dies
    assert_eq!(r.wait(5), Some(3), "stopped");
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    let part = fs::metadata(format!("{}.part", dest.display())).unwrap().len();
    assert!(part > 0 && part < body.len() as u64);
    assert!(!dest.exists());
}

#[test]
fn it_ends_when_nobody_reads_its_output() {
    let body = data(400_000, 5);
    let s = Server::start(&[("/a", Route::Slow { body: body.clone(), chunk: 10_000, ms: 100 })]);
    let d = tempfile::tempdir().unwrap();
    let mut r = start(&Plan { files: vec![pf(s.url("/a"), &d.path().join("a"), &body)], stall_secs: 30, retry_ms: Some(vec![]) });
    r.lines.recv_timeout(Duration::from_secs(10)).unwrap();
    // Our reading thread ends when `lines` is dropped, and with it the pipe's read end.
    drop(std::mem::replace(&mut r.lines, channel().1));
    let code = r.wait(8);
    assert!(code.is_some(), "it went on with nobody to tell");
}

#[cfg(unix)]
#[test]
fn it_ends_when_its_parent_is_killed_though_its_stdin_stays_open() {
    let body = data(2_000_000, 6);
    let s = Server::start(&[("/a", Route::Slow { body: body.clone(), chunk: 10_000, ms: 100 })]);
    let d = tempfile::tempdir().unwrap();
    let plan = Plan { files: vec![pf(s.url("/a"), &d.path().join("a"), &body)], stall_secs: 30, retry_ms: Some(vec![]) };
    let (child_pid, writer_pid) = (d.path().join("child.pid"), d.path().join("writer.pid"));
    // A shell (the parent) runs `writer | child`: the writer keeps the child's stdin open, so that only the parent's going tells it.
    // (`$$` inside ( ) is the outer shell's: each side is a shell of its own, and `exec` keeps its pid.)
    let script = r#"sh -c 'echo $$ > "$WPID"; printf "%s\n" "$PLAN"; exec sleep 60' | sh -c 'echo $$ > "$CPID"; exec "$BIN"'"#;
    let mut parent = Command::new("sh")
        .arg("-c")
        .arg(script)
        .env("PLAN", serde_json::to_string(&plan).unwrap())
        .env("BIN", BIN)
        .env("CPID", &child_pid)
        .env("WPID", &writer_pid)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let read_pid = |p: &Path| -> String {
        for _ in 0..200 {
            if let Ok(t) = fs::read_to_string(p)
                && !t.trim().is_empty()
            {
                return t.trim().to_string();
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("no pid in {}", p.display());
    };
    let (cpid, wpid) = (read_pid(&child_pid), read_pid(&writer_pid));
    let alive = |pid: &str| Command::new("kill").args(["-0", pid]).stderr(Stdio::null()).status().unwrap().success();
    // It is downloading.
    let part = format!("{}.part", d.path().join("a").display());
    for _ in 0..200 {
        if fs::metadata(&part).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(alive(&cpid), "the child runs");
    parent.kill().unwrap(); // SIGKILL: the shell does not clean up
    let _ = parent.wait();
    let until = Instant::now() + Duration::from_secs(5);
    while alive(&cpid) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    let still = alive(&cpid);
    let _ = Command::new("kill").args([&wpid]).status();
    if still {
        let _ = Command::new("kill").args(["-9", &cpid]).status();
    }
    assert!(!still, "the child ended after its parent was killed");
}

#[test]
fn an_archive_is_unpacked_and_removed() {
    let ar = targz(&[("top/prog", b"#!/bin/sh\necho hi\n", 0o644), ("top/lib.so", b"l", 0o644)], &[]);
    let s = Server::start(&[("/p.tar.gz", Route::File(ar.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("dl/p.tar.gz");
    let to = d.path().join("prog/1.0");
    let mut f = pf(s.url("/p.tar.gz"), &dest, &ar);
    f.unpack = Some(Unpack { to: to.to_string_lossy().into_owned(), strip: 0, find: "prog".into() });
    let mut r = start(&Plan { files: vec![f.clone()], stall_secs: 10, retry_ms: Some(vec![]) });
    let lines = r.all();
    assert_eq!(r.wait(5), Some(0), "{lines:?}");
    assert!(lines.iter().any(|l| matches!(l, Progress::File { phase: Some(Phase::Unpack), .. })), "{lines:?}");
    assert!(to.join("prog").exists() && to.join("lib.so").exists());
    assert!(!dest.exists(), "the archive is removed once unpacked");
    // Done already: asked again, it fetches nothing.
    s.clear();
    let mut r = start(&Plan { files: vec![f], stall_secs: 10, retry_ms: Some(vec![]) });
    let lines = r.all();
    assert_eq!(lines.last(), Some(&Progress::Done { done: true }));
    assert!(s.hits().is_empty());
}

#[test]
fn not_enough_disk_is_said_before_anything_is_fetched() {
    let s = Server::start(&[("/a", Route::File(vec![1; 10]))]);
    let d = tempfile::tempdir().unwrap();
    let f =
        PlanFile { url: s.url("/a"), dest: d.path().join("a").to_string_lossy().into_owned(), bytes: Some(1 << 60), ..Default::default() };
    let mut r = start(&Plan { files: vec![f], stall_secs: 5, retry_ms: Some(vec![]) });
    let lines = r.all();
    assert!(matches!(lines.last(), Some(Progress::Error { error }) if error.starts_with("Not enough disk space")), "{lines:?}");
    assert!(s.hits().is_empty());
}

#[test]
fn the_proxy_variables_are_used_except_for_this_computer() {
    use std::io::Read;
    // A "proxy" that writes down what it is asked.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for s in l.incoming().flatten().take(1) {
            let mut got = Vec::new();
            let mut b = [0u8; 512];
            while !got.windows(2).any(|w| w == b"\r\n") {
                match (&s).read(&mut b) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => got.extend_from_slice(&b[..n]),
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&got).to_string());
        }
    });
    let d = tempfile::tempdir().unwrap();
    let body = data(2_000, 7);
    let s = Server::start(&[("/a", Route::File(body.clone()))]);
    let run = |url: String, dest: &str| {
        let plan = Plan { files: vec![pf(url, &d.path().join(dest), &body)], stall_secs: 3, retry_ms: Some(vec![]) };
        let mut child = Command::new(BIN)
            .env("HTTPS_PROXY", format!("http://127.0.0.1:{port}"))
            .env("HTTP_PROXY", format!("http://127.0.0.1:{port}"))
            .env("ALL_PROXY", format!("http://127.0.0.1:{port}"))
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut si = child.stdin.take().unwrap();
        writeln!(si, "{}", serde_json::to_string(&plan).unwrap()).unwrap();
        let out = std::io::read_to_string(child.stdout.take().unwrap()).unwrap();
        drop(si);
        child.wait().unwrap();
        out
    };
    // This computer's own addresses go straight.
    let out = run(s.url("/a"), "local");
    assert!(out.trim_end().ends_with(r#"{"done":true}"#), "{out}");
    assert_eq!(fs::read(d.path().join("local")).unwrap(), body);
    assert!(rx.try_recv().is_err(), "the proxy was not asked");
    // Anything else asks the proxy first (here it only listens, so the download fails).
    let out = run("https://downloads.example.invalid/a".into(), "far");
    assert!(out.contains("error"), "{out}");
    let said = rx.recv_timeout(Duration::from_secs(5)).expect("the proxy was asked");
    assert!(said.starts_with("CONNECT downloads.example.invalid:443"), "{said}");
}

#[test]
fn a_cut_connection_is_tried_again_inside_the_child_and_it_ends_with_done() {
    let body = data(300_000, 21);
    let s = Server::start(&[(
        "/a",
        Route::Flaky { body: body.clone(), drops: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(2)), after: 30_000 },
    )]);
    let d = tempfile::tempdir().unwrap();
    let plan = Plan { files: vec![pf(s.url("/a"), &d.path().join("a"), &body)], stall_secs: 5, retry_ms: Some(vec![10, 10, 10]) };
    let mut r = start(&plan);
    let lines = r.all();
    assert!(matches!(lines.last(), Some(Progress::Done { done: true })), "{lines:?}");
    assert!(!lines.iter().any(|l| matches!(l, Progress::Error { .. })), "{lines:?}");
    assert_eq!(fs::read(d.path().join("a")).unwrap(), body);
    assert_eq!(s.hits().len(), 3);
}
