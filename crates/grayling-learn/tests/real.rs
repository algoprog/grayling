//! The real trainer, once: 40 short texts, the real release (read only), the processor, 4 threads. The personal folder it makes loads in
//! the Rust engine and gives other numbers than the release. Ignored: it needs a Python with PyTorch and the release on disk.
//!
//!   GRAYLING_REAL_PYTHON=/tmp/gray-learn-py/bin/python GRAYLING_REAL_RELEASE=~/.cache/hydor/suggest/hydor-suggest-49m-db7f41395e51 \
//!   CUDA_VISIBLE_DEVICES= nice -n 19 cargo test -p grayling-learn --test real -- --ignored --nocapture
#![cfg(unix)]

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use grayling_learn::{Cancel, Clock, Config, Learner, Provider, Pythons, SystemClock};
use grayling_protocol::messages::*;

struct RealPythons(PathBuf);

impl Pythons for RealPythons {
    fn cpu_ready(&self) -> bool {
        self.0.is_file()
    }
    fn prepare_cpu(&self, _: &dyn Fn(String), _: &Cancel) -> Result<(), String> {
        Err("no set-up in this test".into())
    }
    fn gpu_ready(&self, _: &str) -> bool {
        false
    }
    fn prepare_gpu(&self, _: &str, _: &dyn Fn(String), _: &Cancel) -> Result<(), String> {
        Err("never a GPU".into())
    }
    fn cpu_python(&self) -> PathBuf {
        self.0.clone()
    }
    fn gpu_python(&self) -> PathBuf {
        self.0.clone()
    }
}

const SENTENCES: [&str; 8] = [
    "could you please send me the notes from yesterday's meeting about the budget",
    "i think we should move the deadline to the end of next week because of the holidays",
    "thanks for your help with the telescope, the pictures of the moon came out really well",
    "the drone flew over the lake and the footage looks great in the evening light",
    "we need to rewrite the ranking model so that it works better on short queries",
    "can you remind me to review the paper before the conference deadline on friday",
    "my mount is tracking nicely tonight and the stars look sharp across the whole frame",
    "let me know if the new retrieval results look any better than the old baseline",
];

#[test]
#[ignore = "needs a Python with PyTorch (GRAYLING_REAL_PYTHON) and the real release (GRAYLING_REAL_RELEASE)"]
fn the_real_trainer_makes_a_personal_model_the_rust_engine_loads_and_it_differs_from_the_release() {
    let python = PathBuf::from(std::env::var("GRAYLING_REAL_PYTHON").unwrap_or_else(|_| "/tmp/gray-learn-py/bin/python".into()));
    let release = PathBuf::from(std::env::var("GRAYLING_REAL_RELEASE").expect("GRAYLING_REAL_RELEASE: the release folder (read only)"));
    assert!(python.is_file() && release.join("model.safetensors").is_file());
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    let now = SystemClock.now_ms();
    let hooks = fake_hooks(&release, 1);
    hooks.settings.lock().unwrap().train_threads = 4;
    hooks.settings.lock().unwrap().train_gpu = false;
    *hooks.release.lock().unwrap() = Ok(grayling_learn::Release { dir: release.clone(), base: "real".into() });
    let mut cfg = Config::here(&data);
    cfg.max_own_tokens = 2000;
    cfg.timings.grace_stop = Duration::from_secs(5);
    let learner = Learner::new(cfg, hooks.clone(), Arc::new(RealPythons(python)));
    *hooks.learner.lock().unwrap() = Some(learner.clone());
    learner.start();
    let texts: Vec<Line> = (0..40).map(|i| user(now - 100_000 + i, &format!("{} ({i})", SENTENCES[(i % 8) as usize]))).collect();
    hooks.providers.lock().unwrap().insert(1, lines(texts));
    learner.provide(1, Provider::new("hydor", ""), Provide { on: true, typed_at: 0 });
    let t0 = Instant::now();
    learner.learn(LearnAction::Now).unwrap();
    let mut last = None;
    while learner.active() {
        let s = learner.training();
        if s.progress != last {
            println!("[{:>5.1}s] {:?} {:?} {:?}", t0.elapsed().as_secs_f32(), s.state, s.progress, s.detail);
            last = s.progress;
        }
        assert!(t0.elapsed() < Duration::from_secs(40 * 60), "too slow");
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("took {:.1}s; status: {:?}", t0.elapsed().as_secs_f32(), learner.training());
    let personal = data.join("personal");
    for f in ["model.safetensors", "config.json", "meta.json", "state.json"] {
        assert!(personal.join(f).is_file(), "{f} is missing; status {:?}", learner.training());
    }
    let state: serde_json::Value = serde_json::from_slice(&std::fs::read(personal.join("state.json")).unwrap()).unwrap();
    println!("state.json: {state}");
    assert!(state["tokens"].as_u64().unwrap() > 100);
    assert!(state["languages"].as_object().is_some_and(|l| !l.is_empty()));
    let meta: serde_json::Value = serde_json::from_slice(&std::fs::read(personal.join("meta.json")).unwrap()).unwrap();
    println!("meta.json format: {}", meta["format"]);
    assert_eq!(meta["format"], "hydor-suggest-personal/1", "the release says hydor-suggest/1: what is written keeps that");
    assert_eq!(mode(&personal.join("model.safetensors")), 0o600);
    assert!(!personal.join("train").exists() && !personal.join(".resume").exists());
    // The Rust engine loads it, and it gives other numbers than the release.
    let cfg_text = std::fs::read_to_string(personal.join("config.json")).unwrap();
    let cfg = grayling::config::SlmConfig::from_release_json(&cfg_text).unwrap();
    let mine = grayling::slm::Slm::load(&cfg, &personal.join("model.safetensors"), 4).unwrap();
    let base_cfg = grayling::config::SlmConfig::from_release_json(&std::fs::read_to_string(release.join("config.json")).unwrap()).unwrap();
    let base = grayling::slm::Slm::load(&base_cfg, &release.join("model.safetensors"), 4).unwrap();
    let ids: Vec<u32> = vec![1, 4, 300, 1200, 800, 2500, 99];
    let (a, _) = mine.last_logits(&ids, None).unwrap();
    let (b, _) = base.last_logits(&ids, None).unwrap();
    assert_eq!(a.len(), b.len());
    let finite = a.iter().filter(|x| x.is_finite()).count();
    assert!(finite > a.len() / 2 && a.iter().all(|x| !x.is_nan()));
    let worst = a.iter().zip(&b).filter(|(x, y)| x.is_finite() && y.is_finite()).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
    println!("largest difference between the personal model's logits and the release's: {worst}");
    assert!(worst > 0.0, "the personal model gives the same numbers as the release");
    // The release was only read.
    assert!(!release.join("__pycache__").exists());
}
