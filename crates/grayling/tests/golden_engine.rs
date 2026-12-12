//! The whole engine against the Python engine's answers on the tiny random models (`tests/golden/engine.json`, made by
//! `tools/golden/make.py`): eight runs (the small model alone, with the language model, with the personal model, each with the greedy and
//! the whole-word confidence), every request of each, in order.

use std::path::{Path, PathBuf};

use grayling::api::{Answer, Calibration, LoadOptions, Request, WordConf};
use grayling::fixes::Scorer;
use grayling::llm::LargeModel;
use grayling::{Engine, Result};
use serde_json::Value;

/// The word fixer's scorer with the list of misspellings the Python engine had when it made the answers (the engine's own list has grown
/// since: Wikipedia's common misspellings).
fn python_scorer() -> Scorer {
    let listed = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/misspellings_python.json")).unwrap();
    Scorer::from_json(include_str!("../src/data/typo.json"), &listed).unwrap()
}

fn golden() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

/// The fake language model of make.py: for a prompt whose last token is t, the ids and log-probabilities of entry t.
struct FakeLlm(Vec<(Vec<u32>, Vec<f32>)>);

impl FakeLlm {
    fn load() -> FakeLlm {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(golden().join("fake-llm.json")).unwrap()).unwrap();
        FakeLlm(
            v.as_array()
                .unwrap()
                .iter()
                .map(|e| {
                    (
                        e[0].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect(),
                        e[1].as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect(),
                    )
                })
                .collect(),
        )
    }
}

impl LargeModel for FakeLlm {
    fn top_logprobs(&mut self, prompt: &[u32]) -> Result<Vec<(u32, f32)>> {
        let last = prompt.last().copied().unwrap_or(0) as usize;
        let (ids, lps) = &self.0[last % self.0.len()];
        Ok(ids.iter().copied().zip(lps.iter().copied()).collect())
    }
}

fn calibration(v: &Value) -> Calibration {
    serde_json::from_value(v.clone()).unwrap()
}

/// Equal within 1e-4 relative or 1e-6 absolute.
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 || (a - b).abs() <= 1e-4 * a.abs().max(b.abs())
}

fn compare(want: &Value, got: &Answer, word_conf: WordConf, label: &str, bad: &mut Vec<String>, rows_differ: &mut usize) {
    let mut fail = |what: &str, w: String, g: String| bad.push(format!("{label}: {what}: want {w}, got {g}"));
    let s = |k: &str| want[k].as_str().unwrap().to_string();
    for (k, g) in [("word", &got.word), ("next", &got.next)] {
        if s(k) != *g {
            fail(k, s(k), g.clone());
        }
    }
    for (k, g) in [("conf", got.conf), ("conf_next", got.conf_next), ("theta", got.theta)] {
        let w = want[k].as_f64().unwrap();
        if !close(w, g) {
            fail(k, w.to_string(), g.to_string());
        }
    }
    for (k, g) in [("show", got.show), ("show_next", got.show_next)] {
        if want[k].as_bool().unwrap() != g {
            fail(k, want[k].to_string(), g.to_string());
        }
    }
    if want["plan"].as_str().unwrap() != got.plan.name() {
        fail("plan", want["plan"].to_string(), got.plan.name().to_string());
    }
    if want.get("lang").and_then(|x| x.as_str()) != got.lang.as_deref() {
        fail("lang", want["lang"].to_string(), format!("{:?}", got.lang));
    }
    if want.get("model").and_then(|x| x.as_str()) != got.model.as_deref() {
        fail("model", want["model"].to_string(), format!("{:?}", got.model));
    }
    // an answer with nothing to say has no `rows` in Python
    let rows = want.get("rows").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
    if rows != got.rows {
        *rows_differ += 1;
        if word_conf == WordConf::Marg {
            fail("rows", rows.to_string(), got.rows.to_string());
        }
    }
    match (want.get("fix"), &got.fix) {
        (None, None) => {}
        (Some(w), Some(g)) => {
            let open = w.get("open").and_then(|x| x.as_bool()).unwrap_or(false);
            if w["back"].as_u64().unwrap() as usize != g.back
                || w["typed"].as_str().unwrap() != g.typed
                || w["word"].as_str().unwrap() != g.word
                || open != g.open
                || !close(w["conf"].as_f64().unwrap(), g.conf)
            {
                fail("fix", w.to_string(), format!("{g:?}"));
            }
        }
        (w, g) => fail("fix", format!("{w:?}"), format!("{g:?}")),
    }
}

#[test]
fn matches_the_python_engine() {
    let g: Value = serde_json::from_str(&std::fs::read_to_string(golden().join("engine.json")).unwrap()).unwrap();
    let requests: Vec<Request> = g["requests"].as_array().unwrap().iter().map(|r| serde_json::from_value(r.clone()).unwrap()).collect();
    let (points, marg) = (calibration(&g["calibration"]), calibration(&g["calibration_marg"]));
    let session = &g["session"];
    let texts: Vec<String> = session["texts"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
    let own: Vec<bool> = session["own"].as_array().unwrap().iter().map(|t| t.as_bool().unwrap()).collect();
    let (mut checked, mut bad, mut rows_differ) = (0usize, Vec::new(), 0usize);
    let runs = g["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 8);
    for run in runs {
        let word_conf = if run["word_conf"] == "marg" { WordConf::Marg } else { WordConf::Greedy };
        let options = LoadOptions { threads: 1, fix: true, word_conf, ..LoadOptions::default() };
        let llm: Option<Box<dyn LargeModel>> = run["llm"].as_bool().unwrap().then(|| Box::new(FakeLlm::load()) as Box<dyn LargeModel>);
        let personal = golden().join("personal");
        let personal = run["personal"].as_bool().unwrap().then_some(personal.as_path());
        let mut engine = Engine::new();
        engine.set_scorer(python_scorer());
        let loaded = engine.load(&golden().join("tiny"), personal, llm, &options, Some(&points), Some(&marg)).unwrap();
        assert_eq!(serde_json::to_value(&loaded).unwrap(), run["loaded"], "{}: what the load answers", run["name"]);
        engine.session(session["id"].as_str().unwrap(), &texts, Some(&own));
        let answers = run["answers"].as_array().unwrap();
        assert_eq!(answers.len(), requests.len());
        let name = format!("{} {}", run["name"].as_str().unwrap(), run["word_conf"].as_str().unwrap());
        let mut run_rows_differ = 0;
        for (i, (req, want)) in requests.iter().zip(answers).enumerate() {
            let got = engine.suggest(req, None).unwrap();
            compare(want, &got, word_conf, &format!("{name} #{i} {:?}", req.text), &mut bad, &mut run_rows_differ);
            checked += 1;
        }
        eprintln!("{name}: {} requests, {run_rows_differ} with another number of rows", answers.len());
        rows_differ += run_rows_differ;
    }
    eprintln!(
        "{checked} answers checked, {} differences, {rows_differ} with another number of rows (greedy runs count, they do not fail)",
        bad.len()
    );
    assert!(
        bad.is_empty(),
        "{} of {checked} differ; the first:\n{}",
        bad.len(),
        bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n")
    );
}
