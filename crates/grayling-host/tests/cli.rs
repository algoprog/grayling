//! The command line, run as the program: version, status, info, stop, suggest, and a signal.
#![cfg(unix)]

mod common;

use std::process::Command;
use std::time::Duration;

use common::*;
use grayling_protocol::client::Client;
use grayling_protocol::paths::Paths;

fn run(home: &std::path::Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(BIN).args(args).env("GRAYLING_HOME", home).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
}

#[test]
fn version_help_and_mistakes() {
    let h = home();
    let (c, out, _) = run(h.path(), &["version"]);
    assert_eq!(c, 0);
    assert!(out.starts_with("grayling 0.1.0 (protocol 1)"), "{out}");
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

#[test]
fn status_info_and_stop_of_a_running_host() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    let mut s = spawn_serve(h.path(), &[], &[]);
    assert!(until(Duration::from_secs(10), || Client::connect(&opts(&paths, "t"), |_| {}).ok()).is_some());
    let (c, out, _) = run(h.path(), &["status"]);
    assert_eq!(c, 0);
    assert!(out.contains("state:") && out.contains("engine:    0.1.0"), "{out}");
    let (c, out, _) = run(h.path(), &["status", "--json"]);
    assert_eq!(c, 0);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["status"]["engine"], "0.1.0");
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

#[test]
fn suggest_starts_a_host_and_says_why_there_is_no_suggestion() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    // Nothing is set up here (no model folder), so the answer is the reason.
    let o = Command::new(BIN)
        .args(["suggest", "Dear Anna, I hope you are we", "--json", "--wait", "5"])
        .env("GRAYLING_HOME", h.path())
        .env_remove("GRAYLING_MODEL_DIR")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["none"], "failed");
    // The host it started is there, and says what failed.
    let c = Client::connect(&opts(&paths, "t"), |_| {}).unwrap();
    let st = c.state().unwrap().status;
    assert_eq!(st.state, grayling_protocol::messages::State::Failed);
    assert!(st.detail.unwrap().contains("set-up is not available yet"));
    c.stop().unwrap();
}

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
