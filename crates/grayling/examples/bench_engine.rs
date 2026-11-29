//! The engine's speed on the real models: `cargo run --release --example bench_engine -- <release folder> <real.json's folder>
//! [--llm http://127.0.0.1:PORT] [--threads 2] [--runs slm-greedy,slm-marg,both-greedy,both-marg] [--limit N] [--repeat N]`
//!
//! The requests are those of `tools/golden/real.py` (991 of them). For each run: the median and the 90th percentile of the engine's own
//! `ms.total`, the means of its `ms.slm` and `ms.llm`, and the memory after loading and after 100 requests (resident, anonymous and
//! file-backed apart).

use std::path::Path;
use std::time::Duration;

use grayling::Engine;
use grayling::api::{Calibration, LoadOptions, Request, WordConf};
use grayling::llm::{LargeModel, LlamaClient};
use serde_json::Value;

fn status() -> String {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let pick = |k: &str| {
        s.lines()
            .find(|l| l.starts_with(k))
            .map(|l| l.split_whitespace().nth(1).unwrap_or("0").parse::<u64>().unwrap_or(0) / 1024)
            .unwrap_or(0)
    };
    format!("RSS {} MB (anon {} MB, file {} MB)", pick("VmRSS"), pick("RssAnon"), pick("RssFile"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let (model, real) = (args[0].clone(), args[1].clone());
    let threads: usize = flag("--threads").map_or(2, |t| t.parse().unwrap());
    let limit: usize = flag("--limit").map_or(usize::MAX, |t| t.parse().unwrap());
    let repeat: usize = flag("--repeat").map_or(1, |t| t.parse().unwrap());
    let llm_url = flag("--llm");
    let runs = flag("--runs").unwrap_or_else(|| "slm-greedy,slm-marg,both-greedy,both-marg".into());
    let g: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(&real).join("real.json")).unwrap()).unwrap();
    let requests: Vec<Request> =
        g["requests"].as_array().unwrap().iter().map(|r| serde_json::from_value(r.clone()).unwrap()).take(limit).collect();
    let marg: Calibration = serde_json::from_value(g["calibration_marg"].clone()).unwrap();
    let texts: Vec<String> = g["session"]["texts"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
    let own: Vec<bool> = g["session"]["own"].as_array().unwrap().iter().map(|t| t.as_bool().unwrap()).collect();
    for run in runs.split(',') {
        let (who, conf) = run.split_once('-').unwrap();
        let word_conf = if conf == "marg" { WordConf::Marg } else { WordConf::Greedy };
        let options = LoadOptions { threads, fix: true, word_conf, ..LoadOptions::default() };
        let llm: Option<Box<dyn LargeModel>> = (who == "both").then(|| {
            let url = llm_url.as_deref().expect("--llm is needed for a run with the language model");
            Box::new(LlamaClient::new(url, options.k, Duration::from_secs(20)).unwrap()) as Box<dyn LargeModel>
        });
        let t = std::time::Instant::now();
        let mut engine = Engine::new();
        engine.load(Path::new(&model), None, llm, &options, None, Some(&marg)).unwrap();
        let load = t.elapsed();
        engine.session("one", &texts, Some(&own));
        let after_load = status();
        let (mut total, mut slm, mut llm_ms) = (Vec::new(), 0.0, 0.0);
        let mut after_100 = String::new();
        for rep in 0..repeat {
            for (i, r) in requests.iter().enumerate() {
                let a = engine.suggest(r, None).unwrap();
                if rep == 0 || repeat == 1 {
                    total.push(a.ms.total);
                    slm += a.ms.slm;
                    llm_ms += a.ms.llm;
                }
                if rep == 0 && i == 99 {
                    after_100 = status();
                }
            }
        }
        let n = total.len() as f64;
        total.sort_by(|a, b| a.total_cmp(b));
        println!(
            "{run:12} {} requests: p50 {:6.1} ms  p90 {:6.1} ms  (mean slm {:5.1} ms, llm {:5.1} ms; load {:.2} s)\n{:12} after loading: {after_load}\n{:12} after 100 requests: {after_100}",
            total.len(),
            total[total.len() / 2],
            total[total.len() * 9 / 10],
            slm / n,
            llm_ms / n,
            load.as_secs_f64(),
            "",
            ""
        );
    }
}
