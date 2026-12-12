//! The whole engine on the real models, against the Python engine's answers (`dev/real/real.json`, made by `tools/golden/real.py`):
//! 991 requests of 40 languages, with the small model alone (always) and with the language model through a llama-server (when
//! `GRAYLING_LLM` gives its address; `GRAYLING_LLM_ADAPTER` says the server has the correction adapter in it, loaded and not applied). Skipped unless `GRAYLING_REAL` (the folder of real.json) and `GRAYLING_MODEL` (a release folder) are
//! set. Both are only read.
//!
//! What must agree: the words, the decisions (show, plan, language, model, the fix's word and place) and the confidences (1e-3 relative
//! with the small model alone; 5e-3 absolute with the language model, whose numbers vary a little with what the server had cached).
//! Every difference is printed.

use std::path::Path;

use grayling::Engine;
use grayling::api::{Answer, Calibration, LoadOptions, Request, WordConf};
use grayling::llm::{LargeModel, LlamaClient};
use serde_json::Value;

fn close(a: f64, b: f64, rel: f64, abs: f64) -> bool {
    (a - b).abs() <= abs || (a - b).abs() <= rel * a.abs().max(b.abs())
}

/// The differences of one answer from the Python's: (field, want, got).
fn differences(want: &Value, got: &Answer, with_llm: bool) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    let mut put = |k: &'static str, w: String, g: String| out.push((k, w, g));
    let s = |k: &str| want[k].as_str().unwrap().to_string();
    let (rel, abs) = if with_llm { (0.0, 5e-3) } else { (1e-3, 1e-7) };
    for (k, g) in [("word", &got.word), ("next", &got.next)] {
        if s(k) != *g {
            put(k, s(k), g.clone());
        }
    }
    for (k, g, tol) in [("conf", got.conf, (rel, abs)), ("conf_next", got.conf_next, (rel, abs)), ("theta", got.theta, (0.0, 1e-9))] {
        let w = want[k].as_f64().unwrap();
        if !close(w, g, tol.0, tol.1) {
            put(k, w.to_string(), g.to_string());
        }
    }
    for (k, g) in [("show", got.show), ("show_next", got.show_next)] {
        if want[k].as_bool().unwrap() != g {
            put(k, want[k].to_string(), g.to_string());
        }
    }
    if want["plan"].as_str().unwrap() != got.plan.name() {
        put("plan", s("plan"), got.plan.name().into());
    }
    if want.get("lang").and_then(|x| x.as_str()) != got.lang.as_deref() {
        put("lang", want["lang"].to_string(), format!("{:?}", got.lang));
    }
    if want.get("model").and_then(|x| x.as_str()) != got.model.as_deref() {
        put("model", want["model"].to_string(), format!("{:?}", got.model));
    }
    let rows = want.get("rows").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
    if rows != got.rows {
        put("rows", rows.to_string(), got.rows.to_string());
    }
    match (want.get("fix"), &got.fix) {
        (None, None) => {}
        (Some(w), Some(g)) => {
            let open = w.get("open").and_then(|x| x.as_bool()).unwrap_or(false);
            if w["back"].as_u64().unwrap() as usize != g.back
                || w["typed"].as_str().unwrap() != g.typed
                || w["word"].as_str().unwrap() != g.word
                || open != g.open
            {
                put("fix", w.to_string(), format!("{g:?}"));
            } else if !close(w["conf"].as_f64().unwrap(), g.conf, rel.max(1e-3), abs.max(2e-4)) {
                put("fix.conf", w["conf"].to_string(), g.conf.to_string());
            }
        }
        (w, g) => put("fix", format!("{w:?}"), format!("{g:?}")),
    }
    out
}

#[test]
fn real_models() {
    let (Ok(real), Ok(model)) = (std::env::var("GRAYLING_REAL"), std::env::var("GRAYLING_MODEL")) else {
        eprintln!("skipped: GRAYLING_REAL and GRAYLING_MODEL are not set");
        return;
    };
    let llm_url = std::env::var("GRAYLING_LLM").ok();
    // `GRAYLING_LLM_ADAPTER` (any value): the server has the sentence-correction adapter loaded and not applied (`--lora … --lora-init-without-apply`,
    // two slots): every request says the adapter's scale 0, and the answers must be the same as without the adapter.
    let adapter = std::env::var("GRAYLING_LLM_ADAPTER").is_ok();
    let g: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(&real).join("real.json")).unwrap()).unwrap();
    let requests: Vec<Request> = g["requests"].as_array().unwrap().iter().map(|r| serde_json::from_value(r.clone()).unwrap()).collect();
    let marg: Calibration = serde_json::from_value(g["calibration_marg"].clone()).unwrap();
    let session = &g["session"];
    let texts: Vec<String> = session["texts"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
    let own: Vec<bool> = session["own"].as_array().unwrap().iter().map(|t| t.as_bool().unwrap()).collect();
    let mut failures = Vec::new();
    for run in g["runs"].as_array().unwrap() {
        let with_llm = run["llm"].as_bool().unwrap();
        if with_llm && llm_url.is_none() {
            eprintln!("{} {}: skipped, GRAYLING_LLM is not set", run["name"], run["word_conf"]);
            continue;
        }
        let word_conf = if run["word_conf"] == "marg" { WordConf::Marg } else { WordConf::Greedy };
        let options = LoadOptions { threads: 2, fix: true, word_conf, ..LoadOptions::default() };
        let llm: Option<Box<dyn LargeModel>> = llm_url.as_deref().filter(|_| with_llm).map(|u| {
            Box::new(LlamaClient::new(u, options.k, std::time::Duration::from_secs(20)).unwrap().with_adapter(adapter))
                as Box<dyn LargeModel>
        });
        let mut engine = Engine::new();
        // the list of misspellings the Python engine had when it made the answers (the engine's own list has grown since)
        let listed = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/misspellings_python.json")).unwrap();
        engine.set_scorer(grayling::fixes::Scorer::from_json(include_str!("../src/data/typo.json"), &listed).unwrap());
        engine.load(Path::new(&model), None, llm, &options, None, Some(&marg)).unwrap();
        engine.session(session["id"].as_str().unwrap(), &texts, Some(&own));
        let name = format!("{} {}", run["name"].as_str().unwrap(), run["word_conf"].as_str().unwrap());
        let (mut ms, mut diffs, mut words_differ, mut answers_differ) = (Vec::new(), Vec::new(), 0, 0);
        for (i, (req, want)) in requests.iter().zip(run["answers"].as_array().unwrap()).enumerate() {
            let got = engine.suggest(req, None).unwrap();
            ms.push(got.ms.total);
            let d = differences(want, &got, with_llm);
            if !d.is_empty() {
                answers_differ += 1;
                words_differ += d.iter().any(|x| matches!(x.0, "word" | "next" | "fix")) as usize;
                for (k, w, g) in d {
                    diffs.push(format!(
                        "{name} #{i} {:?} ({} {:?}): {k}: python {w}, rust {g}",
                        req.text,
                        req.surface.name_for_log(),
                        req.after
                    ));
                }
            }
        }
        ms.sort_by(|a, b| a.total_cmp(b));
        eprintln!(
            "{name}: {} answers, {answers_differ} differ in some field, {words_differ} in a word; p50 {:.1} ms p90 {:.1} ms (python {:.1} / {:.1})",
            ms.len(),
            ms[ms.len() / 2],
            ms[ms.len() * 9 / 10],
            percentile(run, 0.5),
            percentile(run, 0.9)
        );
        for d in &diffs {
            eprintln!("  {d}");
        }
        if answers_differ > 0 {
            failures.push(format!("{name}: {answers_differ} answers differ ({words_differ} in a word)"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn percentile(run: &Value, q: f64) -> f64 {
    let mut v: Vec<f64> = run["answers"].as_array().unwrap().iter().map(|a| a["ms"]["total"].as_f64().unwrap()).collect();
    v.sort_by(|a, b| a.total_cmp(b));
    v[(v.len() as f64 * q) as usize]
}

trait LogName {
    fn name_for_log(&self) -> &'static str;
}

impl LogName for grayling::Surface {
    fn name_for_log(&self) -> &'static str {
        match self {
            grayling::Surface::Chat => "chat",
            grayling::Surface::Doc => "doc",
            grayling::Surface::Text => "text",
        }
    }
}
