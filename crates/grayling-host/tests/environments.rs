//! Clients of one person and one data folder whose environments differ. On Linux the socket is in `$XDG_RUNTIME_DIR/grayling` when
//! that is set and in `<data>/run` when it is not, so a host started by a service (no `XDG_RUNTIME_DIR`) and a client started from a
//! terminal (which has one) compute different sockets. The host says where it listens in `engine.json`, and a client goes there when
//! the socket it computed does not answer. The data folder comes from HOME here, not from GRAYLING_HOME, which fixes the socket too
//! and would hide the difference.
#![cfg(target_os = "linux")]

mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use common::*;
use grayling_protocol::client::{Client, Options};
use grayling_protocol::paths::{Facts, Os, Paths, current_user};

/// What a process's environment says about where things are: the home folder and the runtime folder (None: not set).
#[derive(Clone)]
struct Env {
    home: PathBuf,
    runtime: Option<PathBuf>,
}

impl Env {
    fn paths(&self) -> Paths {
        let facts = Facts { os: Os::Linux, container: false, user: current_user().unwrap() };
        Paths::resolve_with(&facts, &|k| match k {
            "HOME" => Some(self.home.clone().into_os_string()),
            "XDG_RUNTIME_DIR" => self.runtime.clone().map(PathBuf::into_os_string),
            _ => None,
        })
        .unwrap()
    }

    /// The program, in this environment and no other (what a service or a terminal would give it), with the fake brain.
    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(BIN);
        c.args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &self.home)
            .env("GRAYLING_FAKE", "1")
            .env("XDG_CACHE_HOME", self.home.join("no-cache"))
            .env("HF_ENDPOINT", "http://127.0.0.1:9");
        if let Some(r) = &self.runtime {
            c.env("XDG_RUNTIME_DIR", r);
        }
        c
    }

    fn run(&self, args: &[&str]) -> (i32, String, String) {
        let o = self.command(args).stdin(Stdio::null()).output().unwrap();
        (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
    }
}

/// The host this test started, ended when the test ends however it ends.
struct Host(Child);
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn runtime_dir(base: &Path, name: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let d = base.join(name);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
    d
}

fn scenario(host_runtime: Option<&str>, client_runtimes: &[Option<&str>]) {
    let scratch = home();
    let home = scratch.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let env = |r: Option<&str>| Env { home: home.clone(), runtime: r.map(|n| runtime_dir(scratch.path(), n)) };
    let host_env = env(host_runtime);
    let host_paths = host_env.paths();
    let what = format!("host with {host_runtime:?}");

    let mut host = Host(host_env.command(&["serve"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    let probe = opts(&host_paths, "probe");
    assert!(until(Duration::from_secs(10), || Client::connect(&probe, |_| {}).ok()).is_some(), "{what}: the host did not come up");
    let host_pid = host.0.id();

    for runtime in client_runtimes {
        let client_env = env(*runtime);
        let client_paths = client_env.paths();
        let why = format!("{what}, client with {runtime:?}");
        assert_ne!(client_paths.socket, host_paths.socket, "{why}: the test needs the two to compute different sockets");

        // `grayling status` never starts a host: it goes to the one that runs.
        let (c, out, err) = client_env.run(&["status", "--json"]);
        assert_eq!(c, 0, "{why}: status: {err}");
        assert!(out.contains("\"state\""), "{why}: {out}");
        // `grayling suggest` finds it and gets an answer.
        let (c, out, err) = client_env.run(&["suggest", "Thank", "--json"]);
        let answer: serde_json::Value = serde_json::from_str(out.trim()).unwrap_or_else(|_| panic!("{why}: not an answer: {out:?} {err}"));
        assert_eq!((c, answer["show"].clone()), (0, serde_json::json!(true)), "{why}: {err}");
        // The library, connecting and connecting-or-starting, says hello to the same process.
        let mut o = Options::new("env-test", "1.0.0");
        o.paths = Some(client_paths.clone());
        o.engine = env!("CARGO_PKG_VERSION").into();
        o.request_timeout = Duration::from_secs(10);
        o.start_timeout = Duration::from_secs(5);
        let c = Client::connect(&o, |_| {}).unwrap_or_else(|e| panic!("{why}: connect: {e}"));
        assert_eq!(c.host().pid, host_pid, "{why}");
        drop(c);
        o.program = Some(binary());
        let c = Client::connect_or_start(&o, |_| {}).unwrap_or_else(|e| panic!("{why}: connect_or_start: {e}"));
        assert_eq!(c.host().pid, host_pid, "{why}");
        c.suggest(&req("Thank")).unwrap_or_else(|e| panic!("{why}: suggest: {e}"));
    }

    // One host ran all along: none was added by any of the clients.
    std::thread::sleep(Duration::from_millis(300));
    let hosts = hosts_with_env(&format!("HOME={}", home.display()));
    assert_eq!(hosts, vec![host_pid], "{what}: the hosts of this person");
    let (c, out, _) = host_env.run(&["stop"]);
    assert_eq!((c, out.contains("Stopped")), (0, true), "{what}: {out}");
    assert!(wait_exit(&mut host.0, Duration::from_secs(10)).is_some());
}

#[test]
fn a_client_with_another_runtime_folder_finds_the_host_that_runs() {
    // A host started by a service (no XDG_RUNTIME_DIR), and a client started from a terminal.
    scenario(None, &[Some("run-terminal")]);
    // A host started from a terminal, and clients of a service and of another session.
    scenario(Some("run-terminal"), &[None, Some("run-other")]);
}

#[test]
fn an_engine_json_that_names_nothing_usable_is_ignored() {
    let scratch = home();
    let home = scratch.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let env = Env { home: home.clone(), runtime: Some(runtime_dir(scratch.path(), "run")) };
    let paths = env.paths();
    std::fs::create_dir_all(&paths.data).unwrap();
    // No host runs. Whatever the file says, the client finds none, and (status never starts one) says so.
    let elsewhere = scratch.path().join("elsewhere.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&elsewhere).unwrap();
    let plain = scratch.path().join("plain");
    std::fs::write(&plain, b"x").unwrap();
    for text in [
        "".to_string(),
        "not json".to_string(),
        "[]".to_string(),
        r#"{"socket": 5}"#.to_string(),
        r#"{"socket": "relative/engine.sock"}"#.to_string(),
        format!(r#"{{"socket": "{}"}}"#, plain.display()),
        format!(r#"{{"socket": "{}"}}"#, scratch.path().display()),
        format!(r#"{{"socket": "{}/nothing-here.sock"}}"#, scratch.path().display()),
    ] {
        std::fs::write(&paths.info, &text).unwrap();
        assert_eq!(paths.announced_socket(), None, "{text}");
        assert_eq!(env.run(&["status"]).0, 1, "{text}");
    }
    // A socket file of this person's is taken as named (whether it answers is found out by connecting).
    std::fs::write(&paths.info, format!(r#"{{"socket": "{}"}}"#, elsewhere.display())).unwrap();
    assert!(paths.announced_socket().is_some());
}
