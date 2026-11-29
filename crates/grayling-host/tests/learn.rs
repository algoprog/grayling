//! Learning through the real host: a client that has texts connects, a run is asked for, the host sends it the `texts` event, it writes
//! its file and answers, a fake trainer learns, and the model is put in place. The adapter of `grayling_host::learn` between them.
#![cfg(unix)]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use grayling_host::learn::{LearnAdapter, LearnOptions};
use grayling_host::seams::Store;
use grayling_host::testing::{Fakes, TestHost};
use grayling_learn::{Cancel, Pythons};
use grayling_protocol::messages::*;
use grayling_protocol::paths::Paths;
use serde_json::json;

struct Py(PathBuf);

impl Pythons for Py {
    fn cpu_ready(&self) -> bool {
        true
    }
    fn prepare_cpu(&self, _: &dyn Fn(String), _: &Cancel) -> Result<(), String> {
        Ok(())
    }
    fn gpu_ready(&self, _: &str) -> bool {
        true
    }
    fn prepare_gpu(&self, _: &str, _: &dyn Fn(String), _: &Cancel) -> Result<(), String> {
        Ok(())
    }
    fn cpu_python(&self) -> PathBuf {
        self.0.clone()
    }
    fn gpu_python(&self) -> PathBuf {
        self.0.clone()
    }
}

const FAKE: &str = r#"#!/bin/sh
shift 2
while [ $# -gt 0 ]; do case "$1" in --out) out=$2; shift;; --texts) texts=$2; shift;; esac; shift; done
echo '{"progress": {"done": 1, "total": 1}}'
mkdir -p "$out"; echo w > "$out/model.safetensors"; echo '{}' > "$out/config.json"
echo '{"done": true, "tokens": 77, "seconds": 0.1, "languages": {"eng_Latn": 70}}'
"#;

fn lines(n: u64) -> String {
    (0..n).map(|i| json!({"kind": "user", "text": format!("message {i}"), "ts": 1000 + i}).to_string() + "\n").collect()
}

struct Rig {
    host: TestHost,
    adapter: Arc<LearnAdapter>,
    data: PathBuf,
    _home: tempfile::TempDir,
    _py: tempfile::TempDir,
}

fn rig() -> Rig {
    let home = home();
    let py = tempfile::tempdir().unwrap();
    let script = py.path().join("python");
    fs::write(&script, FAKE).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let data = Paths::for_home(home.path()).unwrap().data;
    let fakes = Fakes::new();
    fakes.store.mark_used(1);
    let adapter = LearnAdapter::new(LearnOptions {
        data: data.clone(),
        store: fakes.store.clone(),
        setup: fakes.setup.clone(),
        memory: fakes.memory.clone(),
        pythons: Arc::new(Py(script)),
    });
    let mut parts = fakes.parts();
    parts.learn = adapter.clone();
    let host = TestHost::start(home.path(), "0.1.0", quiet(), parts).unwrap();
    adapter.attach_procs(host.service.procs().clone());
    Rig { host, adapter, data, _home: home, _py: py }
}

#[test]
fn a_client_with_texts_gets_the_event_writes_its_file_and_the_model_is_learned() {
    let r = rig();
    let (c, rx) = client_events(&r.host.paths, "hydor");
    c.provide(true, 0).unwrap();
    assert_eq!(c.state().unwrap().status.training.state, TrainState::Waiting);
    let s = c.learn(LearnAction::Now).unwrap();
    assert_eq!(s.status.training.state, TrainState::Running);
    // The host asks for the texts.
    let ev = loop {
        match rx.recv_timeout(Duration::from_secs(10)).expect("a texts event") {
            Event::Texts(t) => break t,
            _ => continue,
        }
    };
    assert!(fs::metadata(&ev.file).unwrap().len() == 0, "an empty private file that exists");
    assert_eq!(fs::metadata(&ev.file).unwrap().permissions().mode() & 0o777, 0o600);
    fs::write(&ev.file, lines(4)).unwrap();
    let a = c.request("texts", json!({"ref": ev.reference, "user": 4, "agent": 0, "doc": 0, "fresh": 4})).unwrap();
    assert_eq!(a["ok"], true);
    // The model comes in; the host is told, and the status says so.
    let personal = r.data.join("personal");
    let model = until(Duration::from_secs(20), || personal.join("model.safetensors").exists().then_some(())).is_some();
    assert!(model, "the model did not come in");
    assert!(until(Duration::from_secs(10), || (c.state().ok()?.status.training.state != TrainState::Running).then_some(())).is_some());
    let t = c.state().unwrap().status.training;
    assert!(t.last_at.is_some(), "{t:?}");
    assert!(fs::read_to_string(personal.join("state.json")).unwrap().contains("\"tokens\":77"));
    assert!(r.host.service.procs().tracked().is_empty(), "the run is forgotten when it ends");
    assert!(!personal.join("train").exists());
    assert!(!r.adapter.learner().active());
}

#[test]
fn a_client_that_is_away_is_named_when_a_run_is_asked_for_and_nothing_starts() {
    let r = rig();
    {
        let c = client(&r.host.paths, "hydor");
        c.provide(true, 0).unwrap();
        assert_eq!(r.adapter.learner().known_providers().len(), 1);
    }
    // Hydor closes: the host sees it go.
    let other = client(&r.host.paths, "cli");
    assert!(
        until(Duration::from_secs(5), || (other.info().ok()?.clients.len() == 1).then_some(())).is_some(),
        "the host did not see hydor go"
    );
    let err = other.learn(LearnAction::Now).expect_err("refused");
    assert_eq!(err.code(), Some("cannot"));
    assert!(err.to_string().contains("Open Hydor first: its texts are learned from too"), "{err}");
    assert_eq!(other.state().unwrap().status.training.state, TrainState::Waiting);
    assert!(!r.adapter.learner().active());
}
