//! The engine's thread on its own: the queue's rules without a socket.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use grayling_host::testing::{FakeBrain, FakeScript};
use grayling_host::worker::{JobResult, LoadSpec, Worker, WorkerConfig, WorkerEvent};
use grayling_protocol::messages::SuggestRequest;

fn spec() -> LoadSpec {
    LoadSpec {
        model_dir: std::env::temp_dir(),
        personal_dir: None,
        llm_url: None,
        llm_adapter: false,
        threads: 1,
        calibration: None,
        calibration_marg: None,
        words: None,
        correct: None,
    }
}

fn req(t: &str) -> SuggestRequest {
    SuggestRequest { text: t.into(), ..Default::default() }
}

fn worker(script: &Arc<FakeScript>, cfg: WorkerConfig) -> (Worker, Arc<Mutex<Vec<WorkerEvent>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let e2 = events.clone();
    let s = script.clone();
    let w = Worker::spawn(Box::new(move || Box::new(FakeBrain(s))), cfg, move |e| e2.lock().unwrap().push(e));
    (w, events)
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

#[test]
fn load_then_requests_in_order() {
    let script = FakeScript::new();
    let (w, _) = worker(&script, WorkerConfig::default());
    let rt = rt();
    assert!(!w.is_loaded());
    rt.block_on(w.load(spec())).unwrap().unwrap();
    assert!(w.is_loaded());
    let jobs: Vec<_> = (0..5).map(|i| w.submit(req(&format!("r{i}")), None).1).collect();
    for (i, j) in jobs.into_iter().enumerate() {
        let JobResult::Answer(a) = rt.block_on(j).unwrap() else { panic!() };
        assert_eq!(a.word, format!("ans:r{i}"));
    }
    let started: Vec<_> = script.log().into_iter().filter(|l| l.starts_with("suggest:")).collect();
    assert_eq!(started, ["suggest:r0", "suggest:r1", "suggest:r2", "suggest:r3", "suggest:r4"]);
    assert!(w.shutdown(Duration::from_secs(2)));
}

#[test]
fn a_load_that_fails_says_why_and_leaves_it_unloaded() {
    let script = FakeScript::new();
    script.fail_load.store(true, Ordering::SeqCst);
    let (w, _) = worker(&script, WorkerConfig::default());
    let e = rt().block_on(w.load(spec())).unwrap().unwrap_err();
    assert_eq!(e, "the models are broken");
    assert!(!w.is_loaded());
    w.shutdown(Duration::from_secs(2));
}

#[test]
fn unloading_drops_what_waits_and_stops_what_decodes() {
    let script = FakeScript::new();
    script.set_delay(|_| Duration::from_secs(30));
    let (w, _) = worker(&script, WorkerConfig::default());
    let rt = rt();
    rt.block_on(w.load(spec())).unwrap().unwrap();
    let (_, a) = w.submit(req("a"), None);
    let (_, b) = w.submit(req("b"), None);
    assert!(script.wait_for("suggest:a", Duration::from_secs(2)).is_some());
    w.unload();
    assert!(matches!(rt.block_on(a).unwrap(), JobResult::Dropped));
    assert!(matches!(rt.block_on(b).unwrap(), JobResult::Dropped));
    assert!(script.wait_for("unload", Duration::from_secs(2)).is_some());
    assert!(
        !w.is_loaded() || {
            std::thread::sleep(Duration::from_millis(50));
            !w.is_loaded()
        }
    );
    w.shutdown(Duration::from_secs(2));
}

#[test]
fn shutdown_cancels_the_decode_and_returns_within_the_grace() {
    let script = FakeScript::new();
    script.set_delay(|_| Duration::from_secs(60));
    let (w, _) = worker(&script, WorkerConfig::default());
    let rt = rt();
    rt.block_on(w.load(spec())).unwrap().unwrap();
    let (_, a) = w.submit(req("long"), None);
    assert!(script.wait_for("suggest:long", Duration::from_secs(2)).is_some());
    let t0 = Instant::now();
    assert!(w.shutdown(Duration::from_secs(3)));
    assert!(t0.elapsed() < Duration::from_secs(2));
    assert!(matches!(rt.block_on(a).unwrap(), JobResult::Dropped));
}

#[test]
fn drain_waits_for_what_is_decoding() {
    let script = FakeScript::new();
    script.set_delay(|_| Duration::from_millis(300));
    let (w, _) = worker(&script, WorkerConfig::default());
    let rt = rt();
    rt.block_on(w.load(spec())).unwrap().unwrap();
    let (_, a) = w.submit(req("x"), None);
    assert!(script.wait_for("suggest:x", Duration::from_secs(2)).is_some());
    w.drain_blocking(Duration::from_secs(5));
    assert!(!w.is_busy());
    assert!(matches!(rt.block_on(a).unwrap(), JobResult::Answer(_)));
    w.shutdown(Duration::from_secs(2));
}

#[test]
fn idle_unload_is_told_and_a_panic_is_told_too() {
    let script = FakeScript::new();
    let cfg = WorkerConfig { idle: Duration::from_millis(200), ..WorkerConfig::default() };
    let (w, events) = worker(&script, cfg);
    let rt = rt();
    rt.block_on(w.load(spec())).unwrap().unwrap();
    let t0 = Instant::now();
    while events.lock().unwrap().is_empty() && t0.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(events.lock().unwrap().clone(), vec![WorkerEvent::Unloaded]);
    assert!(!w.is_loaded());
    // A panic in the brain does not take the thread with it.
    rt.block_on(w.load(spec())).unwrap().unwrap();
    *script.panic_on.lock().unwrap() = Some("bad".into());
    let (_, j) = w.submit(req("bad"), None);
    assert!(matches!(rt.block_on(j).unwrap(), JobResult::Failed(_)));
    // (The answer may come a moment before the event.)
    let t0 = Instant::now();
    while !matches!(events.lock().unwrap().last(), Some(WorkerEvent::Crashed(_))) && t0.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(events.lock().unwrap().last(), Some(WorkerEvent::Crashed(_))));
    rt.block_on(w.load(spec())).unwrap().unwrap();
    let (_, j) = w.submit(req("fine"), None);
    assert!(matches!(rt.block_on(j).unwrap(), JobResult::Answer(_)));
    w.shutdown(Duration::from_secs(2));
}

#[test]
fn control_messages_reach_the_brain_before_the_next_request() {
    let script = FakeScript::new();
    let (w, _) = worker(&script, WorkerConfig::default());
    let rt = rt();
    rt.block_on(w.load(spec())).unwrap().unwrap();
    w.set_llm(Some("http://127.0.0.1:1".into()));
    w.session("s".into(), vec!["a".into()], None);
    let (_, j) = w.submit(req("q"), None);
    rt.block_on(j).unwrap();
    let log = script.log();
    let pos = |p: &str| log.iter().position(|l| l.starts_with(p)).unwrap();
    assert!(pos("set_llm:http://127.0.0.1:1") < pos("suggest:q") && pos("session:s:1") < pos("suggest:q"), "{log:?}");
    w.shutdown(Duration::from_secs(2));
}
