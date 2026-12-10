//! The command line, run as the program: version, status, info, stop, suggest, and a signal. The tests that look at the processes
//! of the computer or send a signal are Unix only; the one about a reader of the program's output runs everywhere.

mod common;

use std::process::Command;
use std::time::Duration;

use common::*;
use grayling_protocol::client::Client;
use grayling_protocol::paths::Paths;

#[cfg(unix)]
fn run(home: &std::path::Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(BIN).args(args).env("GRAYLING_HOME", home).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
}

#[cfg(unix)]
#[test]
fn version_help_and_mistakes() {
    let h = home();
    let (c, out, _) = run(h.path(), &["version"]);
    assert_eq!(c, 0);
    assert!(out.starts_with(concat!("grayling ", env!("CARGO_PKG_VERSION"), " (protocol 1)")), "{out}");
    let (c, out, _) = run(h.path(), &[]);
    assert_eq!(c, 0);
    assert!(out.contains("grayling serve") && out.contains("grayling suggest"));
    let (c, _, err) = run(h.path(), &["frobnicate"]);
    assert_eq!(c, 2);
    assert!(err.contains("not a command"));
    assert_eq!(run(h.path(), &["serve", "--idle-exit"]).0, 2);
    assert_eq!(run(h.path(), &["serve", "--nope"]).0, 2);
    assert_eq!(run(h.path(), &["suggest"]).0, 2);
}

#[cfg(unix)]
#[test]
fn nothing_is_running_status_and_info_say_so_and_stop_is_fine() {
    let h = home();
    let (c, _, err) = run(h.path(), &["status"]);
    assert_eq!(c, 1);
    assert!(err.contains("not running"), "{err}");
    assert_eq!(run(h.path(), &["info"]).0, 1);
    let (c, out, _) = run(h.path(), &["stop"]);
    assert_eq!(c, 0);
    assert!(out.contains("not running"));
    // None of it started a host.
    assert!(hosts_of(h.path()).is_empty());
}

#[cfg(unix)]
#[test]
fn status_info_and_stop_of_a_running_host() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    let mut s = spawn_serve(h.path(), &[], &[]);
    assert!(until(Duration::from_secs(10), || Client::connect(&opts(&paths, "t"), |_| {}).ok()).is_some());
    let (c, out, _) = run(h.path(), &["status"]);
    assert_eq!(c, 0);
    assert!(
        out.contains(concat!("Grayling ", env!("CARGO_PKG_VERSION"), " is waiting"))
            && out.contains("Set up:")
            && out.contains("Connected:"),
        "{out}"
    );
    // The waiting text says what will be downloaded: the small model and the language model, or the small model alone.
    // (On: a computer too small for the language model, which `auto` would leave out, says the same.)
    assert_eq!(run(h.path(), &["settings", "llm", "on"]).0, 0);
    let (_, out, _) = run(h.path(), &["status"]);
    assert!(out.contains("(it downloads about 1.1 GB)") || out.contains("(it downloads about 1.2 GB)"), "{out}");
    assert_eq!(run(h.path(), &["settings", "llm", "off"]).0, 0);
    let (_, out, _) = run(h.path(), &["status"]);
    assert!(out.contains("(it downloads about 0.3 GB)"), "{out}");
    assert_eq!(run(h.path(), &["settings", "llm", "auto"]).0, 0);
    let (c, out, _) = run(h.path(), &["status", "--json"]);
    assert_eq!(c, 0);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["status"]["engine"], env!("CARGO_PKG_VERSION"));
    assert!(v["settings"]["threads"].is_number());
    let (c, out, _) = run(h.path(), &["info"]);
    assert_eq!(c, 0);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["pid"], s.id());
    let (c, out, _) = run(h.path(), &["stop"]);
    assert_eq!(c, 0);
    assert!(out.contains("Stopped"), "{out}");
    assert_eq!(wait_exit(&mut s, Duration::from_secs(10)).unwrap().code(), Some(0));
}

#[cfg(unix)]
#[test]
fn suggest_starts_a_host_and_says_why_there_is_no_suggestion() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    // Nothing is set up here (no model folder, no models of Hydor's to take, and nowhere to download from), so the answer is the reason.
    let o = Command::new(BIN)
        .args(["suggest", "Dear Anna, I hope you are we", "--json", "--wait", "5"])
        .env("GRAYLING_HOME", h.path())
        .env("XDG_CACHE_HOME", h.path().join("no-cache"))
        .env("HF_ENDPOINT", "http://127.0.0.1:9")
        .env("GRAYLING_RETRY_MS", "20,20") // (a refused connection is tried again: briefly here)
        .env_remove("GRAYLING_MODEL_DIR")
        .env_remove("GRAYLING_FAKE")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(matches!(v["none"].as_str(), Some("failed" | "starting")), "{v}");
    // The host it started is there, and says what failed (the download has been tried by now, or is being).
    let c = Client::connect(&opts(&paths, "t"), |_| {}).unwrap();
    let st = until(Duration::from_secs(20), || {
        let st = c.state().unwrap().status;
        (st.state == grayling_protocol::messages::State::Failed).then_some(st)
    })
    .expect("the set-up failed");
    assert!(st.detail.is_some_and(|d| !d.is_empty()));
    c.stop().unwrap();
}

#[cfg(unix)]
#[test]
fn retry_and_the_download_address_work_from_the_command_line() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    let mut s = spawn_serve(h.path(), &[], &[("GRAYLING_FAKE", "1")]);
    assert!(until(Duration::from_secs(10), || Client::connect(&opts(&paths, "t"), |_| {}).ok()).is_some());
    let (c, out, err) = run(h.path(), &["retry"]);
    assert_eq!(c, 0, "{err}");
    assert!(out.starts_with("Trying again now.") && out.contains("Word suggestions: "), "{out}");
    assert_eq!(run(h.path(), &["retry", "now"]).0, 2, "retry takes no arguments");
    assert!(run(h.path(), &["retry", "--help"]).1.contains("grayling retry"));
    let (c, out, _) = run(h.path(), &["settings", "mirror", "https://hf-mirror.com"]);
    assert_eq!(c, 0);
    assert!(out.contains("mirror") && out.contains("https://hf-mirror.com"), "{out}");
    let (c, _, err) = run(h.path(), &["settings", "mirror", "http://hf-mirror.com"]);
    assert_eq!(c, 1);
    assert!(err.contains("mirror"), "{err}");
    assert_eq!(run(h.path(), &["settings", "mirror", "\"\""]).0, 0);
    client(&paths, "t").stop().unwrap();
    assert_eq!(wait_exit(&mut s, Duration::from_secs(10)).unwrap().code(), Some(0));
}

#[cfg(unix)]
#[test]
fn a_signal_ends_it_in_good_order() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    let mut s = spawn_serve(h.path(), &[], &[]);
    assert!(until(Duration::from_secs(10), || Client::connect(&opts(&paths, "t"), |_| {}).ok()).is_some());
    #[allow(unsafe_code)]
    // SAFETY: SIGTERM to the process this test started.
    unsafe {
        libc::kill(s.id() as i32, libc::SIGTERM);
    }
    assert_eq!(wait_exit(&mut s, Duration::from_secs(10)).unwrap().code(), Some(0));
    let grayling_protocol::paths::Socket::Unix(sock) = paths.socket.clone() else { panic!() };
    assert!(!sock.exists() && !paths.info.exists());
    // The lock is free again.
    let mut again = spawn_serve(h.path(), &["--or-fail"], &[]);
    assert!(until(Duration::from_secs(10), || Client::connect(&opts(&paths, "t"), |_| {}).ok()).is_some());
    client(&paths, "t").stop().unwrap();
    assert_eq!(wait_exit(&mut again, Duration::from_secs(10)).unwrap().code(), Some(0));
}

/// A program that reads the output of `grayling suggest` through a pipe (a script, `| jq`, Node's execFileSync) is told the end of it
/// when the command ends, not when the host the command started ends. On Windows the host inherited every inheritable handle of
/// the command, among them the write end of that pipe, and held it until its idle end.
#[test]
fn a_reader_of_suggest_through_a_pipe_gets_the_end_when_the_command_ends_not_the_host() {
    use std::io::Read;
    use std::process::Stdio;
    use std::sync::mpsc;

    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    // No host runs in this home, so the command starts one.
    let mut child = Command::new(BIN)
        .args(["suggest", "Thank", "--json"])
        .env("GRAYLING_HOME", h.path())
        .env("GRAYLING_FAKE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (tx, rx) = mpsc::channel();
    for (name, mut pipe) in
        [("stdout", Box::new(child.stdout.take().unwrap()) as Box<dyn Read + Send>), ("stderr", Box::new(child.stderr.take().unwrap()))]
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = pipe.read_to_string(&mut text);
            let _ = tx.send((name, text));
        });
    }
    drop(tx);
    let (mut out, mut err) = (String::new(), String::new());
    for _ in 0..2 {
        // The host lives for its idle 10 minutes, so an end that comes after 30 s is the host's.
        let (name, text) = rx
            .recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|_| panic!("the output of the command did not end within 30 s: the host holds the pipe"));
        if name == "stdout" {
            out = text;
        } else {
            err = text;
        }
    }
    let status = until(Duration::from_secs(10), || child.try_wait().unwrap()).expect("the command did not end");
    assert_eq!(status.code(), Some(0), "{err}");
    let answer: serde_json::Value = serde_json::from_str(out.trim()).unwrap_or_else(|_| panic!("not an answer: {out:?}"));
    assert_eq!(answer["show"], true, "{answer}");
    // The host it started is still running (it was not stopped to close the pipe), and is stopped here.
    let c = Client::connect(&opts(&paths, "t"), |_| {}).expect("the host the command started is not running");
    c.stop().unwrap();
}

#[cfg(unix)]
#[test]
fn correct_prints_the_fixed_sentence_and_says_why_when_there_is_nothing() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    let go = |args: &[&str]| {
        let o = Command::new(BIN).args(args).env("GRAYLING_HOME", h.path()).env("GRAYLING_FAKE", "1").output().unwrap();
        (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
    };
    let (c, out, _) = go(&["correct", "i went to teh store yesterday."]);
    assert_eq!((c, out.trim()), (0, "I went to the store yesterday."));
    let (c, out, _) = go(&["correct", "i went to teh store yesterday.", "--json"]);
    assert_eq!(c, 0);
    let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["text"], "I went to the store yesterday.");
    assert_eq!(v["edits"][0], serde_json::json!({"start": 0, "end": 1, "replacement": "I", "kind": "case"}));
    // a sentence that needs nothing: no answer but the reason, and the exit code 1
    let (c, out, _) = go(&["correct", "All fine.", "--json"]);
    assert_eq!(c, 1);
    assert_eq!(serde_json::from_str::<serde_json::Value>(out.trim()).unwrap(), serde_json::json!({"none": "nothing to fix"}));
    let (c, out, err) = go(&["correct", "All fine."]);
    assert_eq!((c, out.as_str()), (1, ""));
    assert!(err.contains("no correction: nothing to fix"), "{err}");
    let (c, out, _) = go(&["correct", "this is much better than it was", "--improve", "--lang", "en"]);
    assert_eq!(c, 0, "{out}");
    assert!(!out.trim().is_empty());
    assert_eq!(go(&["correct"]).0, 2);
    assert_eq!(go(&["correct", "a", "b"]).0, 2);
    let (c, _, err) = go(&["correct", &"x".repeat(401)]);
    assert_eq!(c, 1, "{err}");
    assert!(err.contains("no correction") || err.contains("bad") || err.contains("400"), "{err}");
    assert_eq!(go(&["stop"]).0, 0);
}
