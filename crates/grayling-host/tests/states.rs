//! The states a person sees: waiting before first use, setting up, failures that wait twice as long each time, memory, off.
#![cfg(unix)]

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use common::*;
use grayling_host::seams::Store;
use grayling_host::testing::{Fakes, TestHost};
use grayling_protocol::messages::*;
use serde_json::json;

const SECS: Duration = Duration::from_secs(5);

fn state(c: &grayling_protocol::client::Client) -> Status {
    c.state().unwrap().status
}

fn none(r: Suggestion) -> String {
    match r {
        Suggestion::None(w) => w,
        Suggestion::Answer(a) => panic!("an answer: {}", a.word),
    }
}

#[test]
fn never_used_it_waits_and_the_first_use_sets_it_up() {
    let h = home();
    let fakes = Fakes::new();
    fakes.setup.ready.store(false, Ordering::SeqCst);
    fakes.setup.prepare_ms.store(600, Ordering::SeqCst);
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    let s = state(&c);
    assert_eq!(s.state, State::Waiting);
    assert!(s.detail.unwrap().contains("1.2 GB"));
    // Looking at the state does not use it: nothing is downloaded.
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fakes.setup.prepares.load(Ordering::SeqCst), 0);
    assert_eq!(fakes.store.used_at(), None);
    // The first warm does.
    c.warm().unwrap();
    assert!(fakes.store.used_at().is_some());
    assert!(until(SECS, || (state(&c).state == State::SettingUp).then_some(())).is_some());
    let d = state(&c).detail.unwrap();
    assert!(d.starts_with("Downloading"), "{d}");
    // The numbers come beside the text, in bytes, while it is downloaded; and are gone when it is not.
    let s = state(&c);
    assert_eq!(s.setup, Some(SetupStatus { what: SetupWhat::Small, done: 0, total: 300_000_000 }));
    // Set up, then loaded.
    assert!(until(SECS, || host.service.is_loaded().then_some(())).is_some());
    assert_eq!(state(&c).state, State::Ready);
    assert_eq!(state(&c).setup, None);
    assert_eq!(fakes.setup.prepares.load(Ordering::SeqCst), 1);
}

/// After an update that pins another model, a person who has used it before is not left at "Getting ready": the apps send nothing
/// while the state says so (they ask for suggestions only when the engine is starting or ready), so the host sets the model up by
/// itself as soon as a client is there, without a warm or a request.
#[test]
fn used_before_and_the_model_gone_it_sets_itself_up_without_a_request() {
    let h = home();
    let fakes = Fakes::new();
    fakes.store.mark_used(1);
    fakes.setup.ready.store(false, Ordering::SeqCst);
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    // Only connected, and looking at the state: no warm, no suggestion.
    let _ = state(&c);
    assert!(
        until(SECS, || (fakes.setup.prepares.load(Ordering::SeqCst) == 1).then_some(())).is_some(),
        "the model was not set up again: the state stays at Getting ready"
    );
    assert!(until(SECS, || host.service.is_loaded().then_some(())).is_some());
    assert_eq!(state(&c).state, State::Ready);
}

#[test]
fn the_status_says_what_the_host_holds_in_memory_and_looks_only_every_five_seconds() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    let m = state(&c).memory.expect("memory");
    assert!(m.host_mb > 0, "the host's own: {m:?}");
    assert_eq!(m.llm_mb, 0, "no llama-server runs");
    // Looked at again at most every 5 s: a second look right after is the same.
    assert_eq!(state(&c).memory, Some(m));
    // On the wire: `memory` is {host_mb, llm_mb}, and `setup` is not there when nothing is downloaded.
    let wire = serde_json::to_value(state(&c)).unwrap();
    assert!(wire["memory"]["host_mb"].is_u64() && wire["memory"]["llm_mb"].is_u64());
    assert!(wire.get("setup").is_none());
}

#[test]
fn used_but_not_set_up_it_says_setting_up_and_is() {
    let h = home();
    let fakes = Fakes::new();
    fakes.setup.ready.store(false, Ordering::SeqCst);
    fakes.setup.prepare_ms.store(600, Ordering::SeqCst);
    fakes.store.mark_used(1);
    let host = start(h.path(), &fakes, quiet());
    let s = state(&client(&host.paths, "t"));
    assert_eq!(s.state, State::SettingUp);
    let d = s.detail.unwrap_or_default();
    assert!(d == "Getting ready" || d.starts_with("Downloading"), "{d}");
    // And it is under way: the set-up was started, with no request.
    assert_eq!(fakes.setup.prepares.load(Ordering::SeqCst), 1);
}

#[test]
fn a_failed_set_up_waits_and_waits_twice_as_long_after_each_failure() {
    let h = home();
    let fakes = Fakes::new();
    fakes.setup.ready.store(false, Ordering::SeqCst);
    *fakes.setup.prepare_error.lock().unwrap() = Some("no space left on device".into());
    let mut t = quiet();
    // Doubled from 500 ms: a loaded runner must not reach the next try inside the checks below.
    t.retry_base = Duration::from_millis(1000);
    let host = start(h.path(), &fakes, t);
    let c = client(&host.paths, "t");
    let prepares = || fakes.setup.prepares.load(Ordering::SeqCst);
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "starting");
    assert!(until(SECS, || (state(&c).state == State::Failed).then_some(())).is_some());
    assert_eq!(state(&c).detail.as_deref(), Some("no space left on device"));
    let first = std::time::Instant::now();
    assert_eq!(prepares(), 1);
    // Every request inside the wait says failed, and starts nothing.
    for _ in 0..5 {
        assert_eq!(none(c.suggest(&req("a")).unwrap()), "failed");
        c.warm().unwrap();
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(prepares(), 1);
    // After 1000 ms the next request tries again, and fails again: now 2000 ms.
    std::thread::sleep(Duration::from_millis(1200).saturating_sub(first.elapsed()));
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "starting");
    assert!(until(SECS, || (prepares() == 2).then_some(())).is_some());
    assert!(until(SECS, || (state(&c).state == State::Failed).then_some(())).is_some());
    let second = std::time::Instant::now();
    std::thread::sleep(Duration::from_millis(1400));
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "failed", "the second wait is longer than the first");
    assert_eq!(prepares(), 2);
    std::thread::sleep(Duration::from_millis(2200).saturating_sub(second.elapsed()));
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "starting");
    assert!(until(SECS, || (prepares() == 3).then_some(())).is_some());
    // When it works again, the waits start over.
    *fakes.setup.prepare_error.lock().unwrap() = None;
    std::thread::sleep(Duration::from_millis(4400));
    c.warm().unwrap();
    assert!(until(SECS, || host.service.is_loaded().then_some(())).is_some());
    assert_eq!(host.service.failed_times(), 0);
}

#[test]
fn try_again_forgets_the_failure_and_starts_set_up_at_once() {
    let h = home();
    let fakes = Fakes::new();
    fakes.setup.ready.store(false, Ordering::SeqCst);
    *fakes.setup.prepare_error.lock().unwrap() = Some("The download of x.bin failed: The connection was cut off".into());
    let mut t = quiet();
    t.retry_base = Duration::from_secs(600); // (without a request for it, the next try is ten minutes away)
    let host = start(h.path(), &fakes, t);
    let c = client(&host.paths, "t");
    let prepares = || fakes.setup.prepares.load(Ordering::SeqCst);
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "starting");
    assert!(until(SECS, || (state(&c).state == State::Failed).then_some(())).is_some());
    assert_eq!((prepares(), host.service.failed_times()), (1, 1));
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "failed");
    c.warm().unwrap();
    assert_eq!(prepares(), 1, "a request inside the wait starts nothing");
    // Try again: the failure is forgotten and the download starts now (and fails again, here).
    c.retry().unwrap();
    assert!(until(SECS, || (prepares() == 2).then_some(())).is_some(), "the set-up was started again");
    assert!(until(SECS, || (state(&c).state == State::Failed && host.service.failed_times() == 1).then_some(())).is_some());
    // And when the cause is gone, it works, with no wait.
    *fakes.setup.prepare_error.lock().unwrap() = None;
    let s = c.retry().unwrap();
    assert!(matches!(s.status.state, State::SettingUp | State::Starting | State::Failed | State::Ready));
    assert!(until(SECS, || host.service.is_loaded().then_some(())).is_some());
    assert_eq!(host.service.failed_times(), 0);
    // Nothing to retry is no error.
    c.retry().unwrap();
}

#[test]
fn the_download_address_reaches_the_set_up_and_a_new_one_tries_a_failure_again() {
    let h = home();
    let fakes = Fakes::new();
    fakes.setup.ready.store(false, Ordering::SeqCst);
    *fakes.setup.prepare_error.lock().unwrap() = Some("The download of x.bin failed: The connection was cut off".into());
    fakes.store.save_settings(&Settings { mirror: "https://hf-mirror.com".into(), ..Settings::default() }).unwrap();
    let mut t = quiet();
    t.retry_base = Duration::from_secs(600);
    let host = start(h.path(), &fakes, t);
    let c = client(&host.paths, "t");
    assert_eq!(*fakes.setup.mirror.lock().unwrap(), "https://hf-mirror.com", "told at the start, from the kept settings");
    let prepares = || fakes.setup.prepares.load(Ordering::SeqCst);
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "starting");
    assert!(until(SECS, || (state(&c).state == State::Failed).then_some(())).is_some());
    assert_eq!(prepares(), 1);
    // A bad address changes nothing.
    let e = c.set(json!({"mirror": "http://hf-mirror.com"})).unwrap_err();
    assert!(e.to_string().contains("mirror"), "{e}");
    assert_eq!(*fakes.setup.mirror.lock().unwrap(), "https://hf-mirror.com");
    assert_eq!(prepares(), 1);
    // Another address: told, and what failed is tried again at once.
    *fakes.setup.prepare_error.lock().unwrap() = None;
    let st = c.set(json!({"mirror": "https://mirror.example"})).unwrap();
    assert_eq!(st.settings.mirror, "https://mirror.example");
    assert_eq!(*fakes.setup.mirror.lock().unwrap(), "https://mirror.example");
    assert!(until(SECS, || host.service.is_loaded().then_some(())).is_some());
    assert_eq!(prepares(), 2);
}

#[test]
fn too_little_memory_is_a_reason_and_is_not_asked_again_at_once() {
    let h = home();
    let fakes = Fakes::new();
    fakes.memory.available_mb.store(600, Ordering::SeqCst);
    let mut t = quiet();
    t.short_memory = Duration::from_millis(500);
    let host = start(h.path(), &fakes, t);
    let c = client(&host.paths, "t");
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "starting");
    assert!(until(SECS, || (none_of(&c) == "memory").then_some(())).is_some());
    let s = state(&c);
    assert_eq!(s.state, State::Ready);
    assert_eq!(s.detail.as_deref(), Some("Waiting for memory: 0.6 GB free, it needs 1.0 GB"));
    // Memory frees up inside the quiet time: nothing is tried yet.
    fakes.memory.available_mb.store(8000, Ordering::SeqCst);
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "memory");
    assert!(!host.service.is_loaded());
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "starting");
    assert!(until(SECS, || host.service.is_loaded().then_some(())).is_some());
}

fn none_of(c: &grayling_protocol::client::Client) -> String {
    match c.suggest(&req("a")).unwrap() {
        Suggestion::None(w) => w,
        Suggestion::Answer(_) => "answer".into(),
    }
}

#[test]
fn off_is_off() {
    let h = home();
    let fakes = Fakes::new();
    let host = TestHost::start_off(h.path(), "0.1.0", quiet(), fakes.parts(), true).unwrap();
    let c = client(&host.paths, "t");
    let s = state(&c);
    assert_eq!(s.state, State::Off);
    assert!(s.detail.unwrap().contains("GRAYLING=off"));
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "off");
    c.warm().unwrap();
    assert_eq!(fakes.store.used_at(), None);
    assert_eq!(fakes.script.count("load"), 0);
}

#[test]
fn the_language_model_states_follow_the_settings_and_the_computers_memory() {
    let h = home();
    let fakes = Fakes::new();
    fakes.memory.total_mb.store(4096, Ordering::SeqCst);
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    // Auto on a computer with 4 GB: the language model needs 8.
    let l = state(&c).llm;
    assert_eq!((l.state, l.total_mb, l.need_mb), (LlmState::Memory, Some(4096), Some(8192)));
    assert!(l.detail.unwrap().contains("at least 8 GB"));
    // Off in the settings.
    let s = c.set(serde_json::json!({"llm": "off"})).unwrap();
    assert_eq!((s.status.llm.state, s.status.llm.detail.as_deref()), (LlmState::Off, Some("Turned off in the settings")));
    // On: whatever the computer has, it starts when typed.
    let s = c.set(serde_json::json!({"llm": "on"})).unwrap();
    assert_eq!(s.status.llm.state, LlmState::Off);
    assert!(s.status.llm.detail.unwrap().contains("Starts when you type"));
    // Auto on a big computer with too little free: the reason, with the numbers.
    drop(host);
    let h = home();
    let fakes = Fakes::new();
    fakes.memory.available_mb.store(1800, Ordering::SeqCst);
    fakes.memory.total_mb.store(16_000, Ordering::SeqCst);
    // (1.8 GB free is enough for the small model, not for the language model.)
    *fakes.setup.llm.lock().unwrap() =
        Some(grayling_host::seams::LlmFiles { binary: "/nonexistent/llama-server".into(), gguf: "/nonexistent/m.gguf".into() });
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let l = until(SECS, || Some(state(&c).llm).filter(|l| l.state == LlmState::Memory)).unwrap();
    assert_eq!((l.free_mb, l.need_mb), (Some(1800), Some(2560)));
    assert!(l.detail.unwrap().contains("Only 1.8 GB of memory is free now"));
}

#[test]
fn stats_come_after_requests() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    assert!(state(&c).stats.is_none());
    wait_loaded(&c, &host);
    for i in 0..10 {
        c.suggest(&req(&format!("t{i}"))).unwrap();
    }
    let st = state(&c).stats.unwrap();
    assert_eq!(st.requests, 10);
    assert!(st.p50_ms.is_some() && st.p90_ms.unwrap() >= st.p50_ms.unwrap());
}
