//! The mixing, the language guess, the session cache and the language model's client, against the Python engine's numbers
//! (tests/golden, made by tools/golden/make.py on tiny random models).

use std::path::PathBuf;
use std::sync::Arc;

use grayling::Plan;
use grayling::cache::{CacheBase, CacheFit, CacheState, SessionCaches, default_fit};
use grayling::lid::{Lid, mostly_letters};
use grayling::llm::{cut_prompt, dense_from_top};
use grayling::mix::{Gate, Switch, gate_features, linear};
use grayling::rows::Row;
use serde_json::Value;

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name)
}

fn golden(name: &str) -> Value {
    let text = std::fs::read_to_string(golden_path(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn f32s(v: &Value) -> Vec<f32> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().map(|f| f as f32).unwrap_or(f32::NAN)).collect()
}

fn u32s(v: &Value) -> Vec<u32> {
    v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect()
}

fn f64s(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect()
}

/// |a - b| within `rel` of b (with a floor of `abs` for values near zero).
fn close(a: f64, b: f64, rel: f64, abs: f64) -> bool {
    (a - b).abs() <= rel * b.abs().max(abs)
}

fn plan_of(name: &str) -> Plan {
    match name {
        "mix" => Plan::Mix,
        "llm" => Plan::Llm,
        other => panic!("unknown plan {other}"),
    }
}

#[test]
fn mix_features_lambda_and_linear_mix_match_python() {
    let gate = Gate::load(&golden_path("tiny/gate.json")).unwrap();
    let m = golden("mix.json");
    let cases = m["cases"].as_array().unwrap();
    assert!(cases.len() >= 6);
    for case in cases {
        let p = f32s(&case["p"]);
        let q = f32s(&case["q"]);
        let unk = case["unk"].as_f64().unwrap();
        let position = case["position"].as_u64().unwrap() as usize;
        let feats = gate_features(&p, &q, unk, position, 1.0);
        let want = f64s(&case["features"]);
        for (i, (a, b)) in feats.iter().zip(&want).enumerate() {
            // the entropies (features 0 and 2) are sums of single-precision logarithms: 1e-6 of themselves, not 1e-9
            let tol = if i == 0 || i == 2 { 1e-6 } else { 1e-9 };
            assert!(close(*a, *b, tol, 1e-12), "feature {i}: {a} vs {b}");
        }
        let golden_lam = case["lam"].as_f64().unwrap();
        let mut f = [0.0; 7];
        f.copy_from_slice(&want);
        let lam = gate.lam(&f);
        assert!(close(lam, golden_lam, 1e-9, 1e-12), "lam {lam} vs {golden_lam}");
        let out = linear(&p, &q, golden_lam);
        for (i, (a, b)) in out.iter().zip(f32s(&case["out"])).enumerate() {
            assert!((a - b).abs() <= 1e-6, "out {i}: {a} vs {b}");
        }
    }
}

#[test]
fn the_switch_and_the_lambda_extremes_match_python() {
    let switch = Switch::load(&golden_path("tiny/switch.json")).unwrap();
    let m = golden("mix.json");
    for pair in m["switch"].as_array().unwrap() {
        let lang = pair[0].as_str();
        assert_eq!(switch.choice(lang).name(), pair[1].as_str().unwrap(), "{lang:?}");
    }
    for pair in m["lam_extremes"].as_array().unwrap() {
        let f: Vec<f64> = f64s(&pair[0]);
        let spec = serde_json::json!({
            "features": ["llm_entropy", "llm_maxp", "slm_entropy", "slm_maxp", "slm_unk", "log1p_pos", "word_start"],
            "w": [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0], "b": 0.0, "mu": [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], "sd": [1e-6, 1e-6, 1e-6, 1e-6, 1e-6, 1e-6, 1e-6]
        });
        let gate = Gate::from_json(&spec.to_string()).unwrap();
        let mut arr = [0.0; 7];
        arr.copy_from_slice(&f);
        let want = pair[1].as_f64().unwrap();
        assert!(close(gate.lam(&arr), want, 1e-9, 1e-300), "{:?}: {} vs {want}", f, gate.lam(&arr));
    }
}

#[test]
fn the_language_guess_matches_python() {
    let lid = Lid::load(&golden_path("tiny")).unwrap().expect("the tiny release has a guess");
    assert_eq!(lid.languages, vec!["eng_Latn", "ell_Grek"]);
    let mut scored = 0;
    for case in golden("lid.json").as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        assert_eq!(mostly_letters(text), case["letters"].as_bool().unwrap(), "letters of {text:?}");
        if case.get("ids").is_none() {
            continue;
        }
        let ids = u32s(&case["ids"]);
        scored += 1;
        let scores = lid.scores(&ids);
        for (i, (a, b)) in scores.iter().zip(f64s(&case["scores"])).enumerate() {
            assert!(close(*a, b, 1e-9, 1e-9), "{text:?} score {i}: {a} vs {b}");
        }
        let g = lid.guess(&ids);
        let want = &case["guess"];
        assert_eq!(g.lang.as_deref(), want[0].as_str(), "{text:?}");
        assert!((g.posterior - want[1].as_f64().unwrap()).abs() < 1e-6, "{text:?}: {} vs {}", g.posterior, want[1]);
        assert_eq!(g.tokens as u64, want[2].as_u64().unwrap(), "{text:?}");
    }
    assert_eq!(scored, 18, "the golden file has 18 contexts with ids");
}

#[test]
fn the_session_cache_matches_python() {
    let c = golden("cache.json");
    let llm = golden("llm.json");
    let v = llm["vocab"].as_u64().unwrap() as u32;
    let texts: Vec<Vec<u32>> = c["texts"].as_array().unwrap().iter().map(u32s).collect();
    let typed = u32s(&c["typed"]);
    let mut sc = SessionCaches::new(v, 2);
    sc.set("s", &texts);
    let mut cases = 0;
    for case in c["cases"].as_array().unwrap() {
        cases += 1;
        let extras: Vec<Vec<u32>> = case["extras"].as_array().unwrap().iter().map(u32s).collect();
        let key = extras.len() as u64;
        let mut st = sc.state(Some("s"), &extras, key);
        st.add_sequence(&typed);
        let fit = default_fit(plan_of(case["fit"].as_str().unwrap()));
        let history = case["history"].as_u64().map(|h| h as u32);
        let typed_flag = case["typed"].as_bool().unwrap();
        assert_eq!(st.n(), case["N"].as_u64().unwrap(), "N");
        let h = history.unwrap_or(st.bos());
        assert_eq!(st.seen(h, typed_flag as u64), case["seen"].as_u64().unwrap() == 1, "seen");
        let (ids, probs) = st.row(h);
        assert_eq!(ids, u32s(&case["ids"]));
        for (a, b) in probs.iter().zip(f64s(&case["probs"])) {
            assert!(close(*a, b, 1e-9, 1e-300), "{a} vs {b}");
        }
        let p: Row = f32s(&case["p"]).into();
        let mixed = st.mix(&p, history, typed_flag, fit);
        for (a, b) in mixed.iter().zip(f32s(&case["mixed"])) {
            assert!((a - b).abs() <= 1e-6, "mixed {a} vs {b}");
        }
    }
    assert!(cases >= 8);
    let mix_fit = default_fit(Plan::Mix);
    assert_eq!(mix_fit.mu(0.0, false), c["empty_mu"].as_f64().unwrap());
    for item in c["mu"].as_array().unwrap() {
        let n = item[0].as_f64().unwrap();
        let seen = item[1].as_u64().unwrap() == 1;
        let want = item[2].as_f64().unwrap();
        assert!(close(default_fit(Plan::Llm).mu(n, seen), want, 1e-9, 1e-300), "mu({n}, {seen})");
    }
}

#[test]
fn the_cache_fork_and_the_bos_are_the_base_vocabulary() {
    let base = Arc::new(CacheBase::new(20, &[vec![1, 2, 3]]));
    let mut st = CacheState::new(base);
    assert_eq!(st.bos(), 20);
    st.add_sequence(&[2, 3]);
    let fork = st.fork();
    assert_eq!(fork.n(), st.n());
    let fit = CacheFit { a: 0.0, b: 0.0, c: 0.0 };
    assert_eq!(fit.mu(5.0, true), 0.5);
}

#[test]
fn the_dense_row_and_the_cut_match_python() {
    let l = golden("llm.json");
    let v = l["vocab"].as_u64().unwrap() as usize;
    for case in l["dense"].as_array().unwrap() {
        let ids = u32s(&case["ids"]);
        let lps = f32s(&case["lps"]);
        let top: Vec<(u32, f32)> = ids.into_iter().zip(lps).collect();
        let tail = if case["tail"].is_null() { None } else { Some(f32s(&case["tail"])) };
        let got = dense_from_top(&top, v, tail.as_deref());
        let want = f32s(&case["out"]);
        assert_eq!(got.len(), want.len());
        for (i, (a, b)) in got.iter().zip(&want).enumerate() {
            assert!((a - b).abs() <= 1e-6, "dense {i}: {a} vs {b}");
        }
    }
    for pair in l["cut"].as_array().unwrap() {
        let n = pair[0].as_u64().unwrap() as u32;
        let ids: Vec<u32> = (0..n).collect();
        assert_eq!(cut_prompt(&ids).len() as u64, pair[1].as_u64().unwrap(), "cut of {n}");
    }
}
