//! llama-server: started as Hydor's llm.ts starts it, health polled, stopped when idle or asked, and its end understood. A fake
//! llama-server (tests/fake_llama.py, Unix, python3) becomes healthy, dies, or hangs.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use grayling_host::llama::{Llama, LlamaConfig, StartOptions};
use grayling_host::procs::Procs;
use grayling_host::seams::LlmFiles;
use grayling_host::testing::Fakes;
use grayling_protocol::messages::*;
use serde_json::{Value, json};

const SECS: Duration = Duration::from_secs(5);

fn have_python() -> bool {
    let ok = std::process::Command::new("python3").arg("--version").output().is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("python3 is not there: the llama tests are skipped");
    }
    ok
}

struct Fake {
    dir: tempfile::TempDir,
}

impl Fake {
    fn new(mode: &str) -> Fake {
        let dir = tempfile::Builder::new().prefix("fake-llama-").tempdir().unwrap();
        let bin = dir.path().join("llama-server");
        std::fs::write(
            &bin,
            format!("#!/usr/bin/env python3\n{}", include_str!("fake_llama.py").trim_start_matches("#!/usr/bin/env python3\n")),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.path().join("model.gguf"), b"not a model").unwrap();
        let f = Fake { dir };
        f.mode(mode);
        f
    }
    fn mode(&self, m: &str) {
        std::fs::write(self.dir.path().join("mode"), m).unwrap();
    }
    fn binary(&self) -> PathBuf {
        self.dir.path().join("llama-server")
    }
    fn gguf(&self) -> PathBuf {
        self.dir.path().join("model.gguf")
    }
    fn opts(&self) -> StartOptions {
        StartOptions { binary: self.binary(), gguf: self.gguf(), threads: 3, adapter: None }
    }
    fn records(&self) -> Vec<Value> {
        let mut v: Vec<(std::time::SystemTime, Value)> = std::fs::read_dir(self.dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("record-"))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?)))
            .collect();
        v.sort_by_key(|x| x.0);
        v.into_iter().map(|x| x.1).collect()
    }
    fn files(&self) -> LlmFiles {
        LlmFiles { binary: self.binary(), gguf: self.gguf() }
    }
}

fn cfg() -> LlamaConfig {
    LlamaConfig {
        load: Duration::from_secs(10),
        idle: Duration::from_secs(60),
        restart_gap: Duration::from_secs(60),
        poll: Duration::from_millis(50),
        kill_grace: Duration::from_millis(400),
    }
}

fn llama(dir: &Path, cfg: LlamaConfig) -> (Arc<Llama>, Arc<Procs>, Arc<std::sync::atomic::AtomicU64>) {
    let procs = Arc::new(Procs::new(&dir.join("pids.json")));
    let changes = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let c2 = changes.clone();
    (
        Llama::new(
            cfg,
            procs.clone(),
            Arc::new(move || {
                c2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }),
        ),
        procs,
        changes,
    )
}

#[tokio::test(flavor = "current_thread")]
async fn with_the_adapter_it_has_two_slots_and_the_adapter_loaded_and_not_applied() {
    if !have_python() {
        return;
    }
    let work = home();
    let fake = Fake::new("healthy");
    std::fs::write(work.path().join("adapter.gguf"), b"not an adapter").unwrap();
    let adapter = work.path().join("adapter.gguf");
    let (l, _procs, _) = llama(work.path(), cfg());
    assert!(!l.adapter());
    l.start(StartOptions { adapter: Some(adapter.clone()), ..fake.opts() }).await.expect("a url");
    assert!(l.adapter() && l.status().state == LlmState::Ready);
    let args: Vec<String> = serde_json::from_value(fake.records().pop().unwrap()["args"].clone()).unwrap();
    let at = |a: &str| args.iter().position(|x| x == a).unwrap_or_else(|| panic!("{a} in {args:?}"));
    assert_eq!(args[at("-np") + 1], "2");
    assert_eq!(args[at("-c") + 1], "4096");
    assert_eq!(args[at("--lora") + 1], path_str(&adapter));
    assert!(args.contains(&"--lora-init-without-apply".to_string()));
    l.stop(None, LlmState::Off);
    assert!(!l.adapter());
}

#[tokio::test(flavor = "current_thread")]
async fn a_server_that_cannot_take_the_adapter_is_started_again_without_it() {
    if !have_python() {
        return;
    }
    let work = home();
    let fake = Fake::new("no-lora");
    std::fs::write(work.path().join("adapter.gguf"), b"x").unwrap();
    let (l, _procs, _) = llama(work.path(), cfg());
    let url = l.start(StartOptions { adapter: Some(work.path().join("adapter.gguf")), ..fake.opts() }).await;
    assert!(url.is_some(), "the language model runs without the adapter");
    assert!(l.running() && !l.adapter() && l.status().state == LlmState::Ready);
    let records = fake.records();
    assert_eq!(records.len(), 2, "started twice");
    let first: Vec<String> = serde_json::from_value(records[0]["args"].clone()).unwrap();
    let second: Vec<String> = serde_json::from_value(records[1]["args"].clone()).unwrap();
    assert!(first.contains(&"--lora".to_string()) && !second.contains(&"--lora".to_string()));
    assert_eq!(second[second.iter().position(|x| x == "-np").unwrap() + 1], "1");
}

#[tokio::test(flavor = "current_thread")]
async fn it_starts_with_llama_servers_arguments_and_environment() {
    if !have_python() {
        return;
    }
    let work = home();
    let fake = Fake::new("healthy");
    let (l, procs, _) = llama(work.path(), cfg());
    assert_eq!(l.status().state, LlmState::Off);
    let url = l.start(fake.opts()).await.expect("a url");
    let port: u16 = url.strip_prefix("http://127.0.0.1:").unwrap().parse().unwrap();
    assert_eq!(l.status().state, LlmState::Ready);
    assert!(l.running() && l.pid().is_some());
    let rec = fake.records().pop().unwrap();
    let args: Vec<String> = serde_json::from_value(rec["args"].clone()).unwrap();
    assert_eq!(
        args,
        [
            "-m",
            &path_str(&fake.gguf()),
            "-t",
            "3",
            "-np",
            "1",
            "-c",
            "2048",
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "--no-webui"
        ]
    );
    let env = rec["env"].as_object().unwrap();
    assert_eq!(env["CUDA_VISIBLE_DEVICES"], "");
    assert_eq!(env["LD_LIBRARY_PATH"], path_str(fake.dir.path()).as_str());
    assert_eq!(env["LLAMA_ARG_CACHE_RAM"], "0");
    // Only a short list: nothing of the host's environment goes on.
    let mut allowed = vec![
        "PATH",
        "HOME",
        "USER",
        "LANG",
        "LC_ALL",
        "TMPDIR",
        "SYSTEMROOT",
        "TEMP",
        "TMP",
        "CUDA_VISIBLE_DEVICES",
        "LD_LIBRARY_PATH",
        "LLAMA_ARG_CACHE_RAM",
        "LC_CTYPE",
    ];
    if cfg!(target_os = "macos") {
        // macOS itself puts this into every process's environment (the host's and the server's alike).
        allowed.push("__CF_USER_TEXT_ENCODING");
    }
    for k in env.keys() {
        assert!(allowed.contains(&k.as_str()), "{k} should not reach llama-server");
    }
    assert_eq!(std::fs::canonicalize(rec["cwd"].as_str().unwrap()).unwrap(), std::fs::canonicalize(fake.dir.path()).unwrap());
    // Its process id is handed to the list of what is ended with the host.
    let pid = l.pid().unwrap();
    assert_eq!(procs.tracked(), vec![pid]);
    let pids: Value = serde_json::from_slice(&std::fs::read(work.path().join("pids.json")).unwrap()).unwrap();
    assert_eq!((pids[0]["kind"].clone(), pids[0]["marker"].clone()), (json!("llama"), json!(path_str(&fake.gguf()))));
    // Started again while it runs: the same server.
    assert_eq!(l.start(fake.opts()).await.as_deref(), Some(url.as_str()));
    assert_eq!(fake.records().len(), 1);
    l.stop(Some("Turned off in the settings"), LlmState::Off);
    assert_eq!(l.status().detail.as_deref(), Some("Turned off in the settings"));
    assert!(until_async(SECS, || !pid_alive_not_zombie(pid)).await);
    assert!(until_async(SECS, || procs.tracked().is_empty()).await);
    assert!(!work.path().join("pids.json").exists());
}

/// Alive and not waiting to be reaped (a child of this test process that ended stays a zombie until waited for).
fn pid_alive_not_zombie(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(s) => !s.rsplit(") ").next().is_some_and(|r| r.starts_with('Z')),
            Err(_) => false,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        // No /proc here: ps prints the state (a zombie's starts with Z), and nothing at all when there is no such process.
        std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .map(|o| {
                let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                !s.is_empty() && !s.starts_with('Z')
            })
            .unwrap_or(false)
    }
}

#[tokio::test(flavor = "current_thread")]
async fn it_waits_while_the_model_loads() {
    if !have_python() {
        return;
    }
    let work = home();
    let fake = Fake::new("loading:1");
    let (l, _p, changes) = llama(work.path(), cfg());
    let t0 = Instant::now();
    let start = {
        let l = l.clone();
        let o = fake.opts();
        tokio::spawn(async move { l.start(o).await })
    };
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(l.status().state, LlmState::Starting);
    assert!(l.is_starting() && !l.running());
    // Asked again meanwhile, it is the same start.
    let again = l.start(fake.opts()).await;
    assert!(again.is_some());
    assert_eq!(start.await.unwrap(), again);
    assert!(t0.elapsed() >= Duration::from_millis(900), "{:?}", t0.elapsed());
    assert_eq!(fake.records().len(), 1);
    assert!(changes.load(std::sync::atomic::Ordering::SeqCst) >= 2);
    l.kill_now();
}

#[tokio::test(flavor = "current_thread")]
async fn one_that_stops_before_it_is_healthy_fails_with_its_last_lines() {
    if !have_python() {
        return;
    }
    let work = home();
    let fake = Fake::new("crash");
    let (l, procs, _) = llama(work.path(), cfg());
    assert_eq!(l.start(fake.opts()).await, None);
    let st = l.status();
    assert_eq!(st.state, LlmState::Failed);
    let d = st.detail.unwrap();
    assert!(d.starts_with("The language model did not start (exit 1)"), "{d}");
    assert!(d.contains("cannot load model: boom"), "{d}");
    assert!(until_async(SECS, || procs.tracked().is_empty()).await);
    // Not tried again inside the gap (a minute), whatever asks.
    fake.mode("healthy");
    assert_eq!(l.start(fake.opts()).await, None);
    assert_eq!(fake.records().len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn one_that_never_gets_healthy_is_given_up_and_killed() {
    if !have_python() {
        return;
    }
    let work = home();
    let fake = Fake::new("hang");
    let mut c = cfg();
    c.load = Duration::from_millis(700);
    let (l, _p, _) = llama(work.path(), c);
    let t0 = Instant::now();
    assert_eq!(l.start(fake.opts()).await, None);
    assert!(t0.elapsed() >= Duration::from_millis(700) && t0.elapsed() < Duration::from_secs(4), "{:?}", t0.elapsed());
    let st = l.status();
    assert_eq!((st.state, st.detail.as_deref()), (LlmState::Failed, Some("The language model took too long to load")));
    let pid = fake.records()[0]["pid"].as_u64().unwrap() as u32;
    assert!(until_async(SECS, || !pid_alive_not_zombie(pid)).await, "the hung server was left running");
    assert!(l.pid().is_none() && l.url().is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn one_that_dies_is_a_failure_with_why_and_starts_again_after_the_gap() {
    if !have_python() {
        return;
    }
    let work = home();
    let fake = Fake::new("die:0.5");
    let mut c = cfg();
    // (Long enough that a busy computer is still inside it when the second start is asked for.)
    c.restart_gap = Duration::from_millis(3000);
    let (l, procs, _) = llama(work.path(), c);
    assert!(l.start(fake.opts()).await.is_some());
    assert!(until_async(SECS, || l.status().state == LlmState::Failed).await);
    let d = l.status().detail.unwrap();
    assert!(d.starts_with("The language model stopped (exit 7)"), "{d}");
    assert!(d.contains("segfault in decode"), "{d}");
    assert!(d.ends_with("It starts again in a minute."), "{d}");
    assert!(!l.running() && l.url().is_none() && l.pid().is_none());
    assert!(until_async(SECS, || procs.tracked().is_empty()).await);
    // Inside the gap: not started. After it: started again.
    fake.mode("healthy");
    assert_eq!(l.start(fake.opts()).await, None);
    assert_eq!(fake.records().len(), 1);
    tokio::time::sleep(Duration::from_millis(3100)).await;
    assert!(l.start(fake.opts()).await.is_some());
    assert_eq!(l.status().state, LlmState::Ready);
    assert_eq!(fake.records().len(), 2);
    l.kill_now();
}

#[tokio::test(flavor = "current_thread")]
async fn it_stops_after_the_idle_time_unless_it_is_used() {
    if !have_python() {
        return;
    }
    let work = home();
    let fake = Fake::new("healthy");
    let mut c = cfg();
    // (Longer than a busy computer needs to start the fake program: the idle time runs from the start.)
    c.idle = Duration::from_millis(2500);
    let (l, _p, _) = llama(work.path(), c);
    assert!(l.start(fake.opts()).await.is_some());
    let pid = l.pid().unwrap();
    // Used now and then, it stays.
    for _ in 0..10 {
        tokio::time::sleep(Duration::from_millis(300)).await;
        l.touch();
    }
    assert!(l.running());
    // Left alone, it stops, and says why.
    assert!(until_async(Duration::from_secs(10), || l.status().state == LlmState::Off).await);
    assert!(l.status().detail.unwrap().starts_with("Stopped after half an hour without a suggestion"));
    assert!(until_async(SECS, || !pid_alive_not_zombie(pid)).await);
}

async fn until_async(within: Duration, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + within;
    while Instant::now() < end {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

#[tokio::test(flavor = "current_thread")]
async fn a_stop_during_the_start_leaves_nothing_running() {
    if !have_python() {
        return;
    }
    let work = home();
    let fake = Fake::new("loading:30");
    let (l, procs, _) = llama(work.path(), cfg());
    let start = {
        let l = l.clone();
        let o = fake.opts();
        tokio::spawn(async move { l.start(o).await })
    };
    assert!(until_async(SECS, || l.pid().is_some()).await);
    let pid = l.pid().unwrap();
    l.stop(None, LlmState::Off);
    assert_eq!(start.await.unwrap(), None);
    assert_eq!(l.status().state, LlmState::Off);
    assert!(until_async(SECS, || !pid_alive_not_zombie(pid)).await);
    assert!(until_async(SECS, || procs.tracked().is_empty()).await);
}

#[tokio::test(flavor = "current_thread")]
async fn one_that_ignores_sigterm_is_killed_after_the_grace() {
    if !have_python() {
        return;
    }
    let work = home();
    let fake = Fake::new("ignore-term");
    let (l, _p, _) = llama(work.path(), cfg());
    assert!(l.start(fake.opts()).await.is_some());
    let pid = l.pid().unwrap();
    let t0 = Instant::now();
    l.stop(None, LlmState::Off);
    assert!(until_async(Duration::from_secs(5), || !pid_alive_not_zombie(pid)).await);
    assert!(t0.elapsed() >= Duration::from_millis(350), "SIGTERM first: {:?}", t0.elapsed());
}

#[tokio::test(flavor = "current_thread")]
async fn kill_now_ends_it_at_once() {
    if !have_python() {
        return;
    }
    let work = home();
    let fake = Fake::new("ignore-term");
    let (l, procs, _) = llama(work.path(), cfg());
    assert!(l.start(fake.opts()).await.is_some());
    let pid = l.pid().unwrap();
    l.kill_now();
    assert!(until_async(Duration::from_secs(2), || !pid_alive_not_zombie(pid)).await);
    assert!(procs.tracked().is_empty());
}

/// Through the host: it starts the server when asked and gives the engine its address, takes it away when the setting says off,
/// and ends it with the host.
#[test]
fn the_host_runs_it_and_tells_the_engine() {
    if !have_python() {
        return;
    }
    let h = home();
    let fake = Fake::new("healthy");
    let fakes = Fakes::new();
    *fakes.setup.llm.lock().unwrap() = Some(fake.files());
    let mut host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    c.set(json!({"llm": "on", "threads": 2})).unwrap();
    wait_loaded(&c, &host);
    let entry = fakes.script.wait_for("set_llm:http://127.0.0.1:", Duration::from_secs(10)).expect("the engine was given the address");
    let l = c.state().unwrap().status.llm;
    assert_eq!(l.state, LlmState::Ready);
    let info = c.info().unwrap();
    let pid = info.llama_pid.expect("the process id is in info");
    assert!(entry.ends_with(&fake.records()[0]["args"][11].as_str().unwrap().to_string()));
    // Threads of the settings go to the server (and the engine is loaded again with them).
    let rec = fake.records().pop().unwrap();
    assert_eq!(rec["args"][3], "2");
    // Off in the settings: the server stops, and the engine is told.
    c.set(json!({"llm": "off"})).unwrap();
    assert!(fakes.script.wait_for("set_llm:-", SECS).is_some());
    assert!(until(SECS, || (!pid_alive_not_zombie(pid)).then_some(())).is_some());
    assert_eq!(c.state().unwrap().status.llm.state, LlmState::Off);
    // On again: a new one.
    c.set(json!({"llm": "on"})).unwrap();
    c.suggest(&req("typing")).unwrap();
    assert!(until(Duration::from_secs(10), || c.info().unwrap().llama_pid).is_some());
    let pid2 = c.info().unwrap().llama_pid.unwrap();
    assert_ne!(pid, pid2);
    // The host's end ends it.
    host.stop();
    assert!(until(SECS, || (!pid_alive_not_zombie(pid2)).then_some(())).is_some());
    assert!(!h.path().join("pids.json").exists() || std::fs::read_to_string(h.path().join("pids.json")).unwrap().trim() == "[]");
}

/// A server that is up while the engine still loads is given to the engine after the load: the load was asked without it.
#[test]
fn one_that_comes_up_while_the_engine_loads_is_given_after_the_load() {
    if !have_python() {
        return;
    }
    let h = home();
    let fake = Fake::new("healthy");
    let fakes = Fakes::new();
    *fakes.setup.llm.lock().unwrap() = Some(fake.files());
    // The engine takes longer to load than the server takes to answer.
    fakes.script.load_ms.store(3000, std::sync::atomic::Ordering::SeqCst);
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    c.set(json!({"llm": "on"})).unwrap();
    c.warm().unwrap();
    until(Duration::from_secs(10), || (c.state().unwrap().status.llm.state == LlmState::Ready).then_some(())).expect("the server is up");
    assert!(!host.service.is_loaded(), "the server came up before the engine loaded, as this test needs");
    assert_eq!(fakes.script.count("set_llm:"), 0);
    assert!(until(Duration::from_secs(10), || host.service.is_loaded().then_some(())).is_some(), "the engine did not load");
    assert!(fakes.script.wait_for("set_llm:http://127.0.0.1:", SECS).is_some(), "the engine was never given the address");
}

/// A server that cannot be fetched is a failure of the language model alone: the small model answers.
#[test]
fn a_language_model_that_cannot_be_fetched_does_not_stop_the_small_one() {
    let h = home();
    let fakes = Fakes::new();
    *fakes.setup.prepare_error.lock().unwrap() = Some("could not download llama.cpp".into());
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    c.set(json!({"llm": "on"})).unwrap();
    wait_loaded(&c, &host);
    let l = until(SECS, || Some(c.state().unwrap().status.llm).filter(|l| l.state == LlmState::Failed)).expect("failed");
    assert_eq!(l.detail.as_deref(), Some("could not download llama.cpp"));
    assert_eq!(c.state().unwrap().status.state, State::Ready);
    assert!(matches!(c.suggest(&req("x")).unwrap(), Suggestion::Answer(_)));
    // Not tried again at every request: once.
    for _ in 0..5 {
        c.suggest(&req("x")).unwrap();
    }
    assert_eq!(fakes.setup.llm_prepares.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// Try again starts the language model's download at once, though its wait has not passed.
#[test]
fn try_again_starts_the_language_models_download_before_its_wait_has_passed() {
    let h = home();
    let fakes = Fakes::new();
    *fakes.setup.prepare_error.lock().unwrap() = Some("The download of m.gguf failed: The connection was cut off".into());
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    c.set(json!({"llm": "on"})).unwrap();
    wait_loaded(&c, &host);
    until(SECS, || Some(c.state().unwrap().status.llm).filter(|l| l.state == LlmState::Failed)).expect("failed");
    let prepares = || fakes.setup.llm_prepares.load(std::sync::atomic::Ordering::SeqCst);
    for _ in 0..3 {
        c.suggest(&req("x")).unwrap();
    }
    assert_eq!(prepares(), 1, "not at every request");
    c.retry().unwrap();
    assert!(until(SECS, || (prepares() == 2).then_some(())).is_some(), "the download was asked for again");
    let l = until(SECS, || Some(c.state().unwrap().status.llm).filter(|l| l.state == LlmState::Failed)).expect("fails again, as set");
    assert!(l.detail.unwrap().contains("cut off"));
}

/// The sentence-correction files are fetched before the language model starts, once, and the server is started with the adapter in it; the
/// engine is told, and the status says a correction can be answered.
#[test]
fn the_correction_files_are_fetched_before_the_server_starts_with_them_in_it() {
    if !have_python() {
        return;
    }
    let h = home();
    let fake = Fake::new("healthy");
    let fakes = Fakes::new();
    *fakes.setup.llm.lock().unwrap() = Some(fake.files());
    let dir = h.path().join("correct");
    std::fs::create_dir_all(&dir).unwrap();
    let files =
        grayling_host::seams::CorrectFiles { adapter: dir.join("a.gguf"), gate: dir.join("gate.json"), vocab: dir.join("vocab.bin") };
    *fakes.setup.correct_pending.lock().unwrap() = Some(files.clone());
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    assert!(c.state().unwrap().status.correct.is_some_and(|s| s.state != LlmState::Ready), "not ready before");
    c.set(json!({"llm": "on"})).unwrap();
    c.warm().unwrap();
    until(Duration::from_secs(10), || (c.state().unwrap().status.llm.state == LlmState::Ready).then_some(())).expect("the server is up");
    assert_eq!(fakes.setup.correct_prepares.load(std::sync::atomic::Ordering::SeqCst), 1);
    let args: Vec<String> = serde_json::from_value(fake.records().pop().unwrap()["args"].clone()).unwrap();
    assert_eq!(args[args.iter().position(|x| x == "--lora").expect("--lora") + 1], files.adapter.display().to_string());
    assert!(args.contains(&"--lora-init-without-apply".to_string()));
    assert!(
        fakes.script.wait_for("set_llm:http://127.0.0.1:", SECS).is_some_and(|l| l.ends_with(" +adapter")),
        "the engine knows the adapter is in"
    );
    assert_eq!(c.state().unwrap().status.correct.map(|s| s.state), Some(LlmState::Ready));
}

/// Files that cannot be fetched are only logged: the server starts without the adapter and suggestions go on.
#[test]
fn correction_files_that_cannot_be_fetched_stop_nothing() {
    if !have_python() {
        return;
    }
    let h = home();
    let fake = Fake::new("healthy");
    let fakes = Fakes::new();
    *fakes.setup.llm.lock().unwrap() = Some(fake.files());
    let dir = h.path().join("correct");
    *fakes.setup.correct_pending.lock().unwrap() =
        Some(grayling_host::seams::CorrectFiles { adapter: dir.join("a.gguf"), gate: dir.join("g"), vocab: dir.join("v") });
    // (Only the correction fetch fails: the server's files are there already.)
    *fakes.setup.prepare_error.lock().unwrap() = Some("offline".into());
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    c.set(json!({"llm": "on"})).unwrap();
    c.warm().unwrap();
    until(Duration::from_secs(10), || (c.state().unwrap().status.llm.state == LlmState::Ready).then_some(())).expect("the server is up");
    let args: Vec<String> = serde_json::from_value(fake.records().pop().unwrap()["args"].clone()).unwrap();
    assert!(!args.contains(&"--lora".to_string()));
    assert!(c.state().unwrap().status.correct.is_some_and(|s| s.state != LlmState::Ready));
    // not tried again at every request
    for _ in 0..3 {
        c.suggest(&req("x")).unwrap();
    }
    assert_eq!(fakes.setup.correct_prepares.load(std::sync::atomic::Ordering::SeqCst), 1);
}
