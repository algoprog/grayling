//! Where one decoding step's time goes, per piece, on the real small model:
//! `cargo run --release --example bench_rows -- <release folder> [threads]`
//!
//! Each piece is timed over many repeats on a row of the real model's size (248,320 entries): the model's step (body and output layer),
//! the log-softmax, the spread to the language model's ids, the argmax and sums that decoding makes, the gate's features and the mixing.

use std::path::Path;
use std::time::{Duration, Instant};

use grayling::config::SlmConfig;
use grayling::llm::dense_from_top;
use grayling::mix::{gate_features, linear};
use grayling::rows::{argmax, sum_at};
use grayling::slm::{Slm, log_softmax};
use grayling::vocab::spread;

fn time<T>(label: &str, n: usize, mut f: impl FnMut() -> T) {
    let mut best = Duration::MAX;
    let mut all = Vec::new();
    for _ in 0..n {
        let t = Instant::now();
        std::hint::black_box(f());
        let d = t.elapsed();
        best = best.min(d);
        all.push(d);
    }
    all.sort();
    println!("{label:44} median {:8.1} us   best {:8.1} us", all[all.len() / 2].as_secs_f64() * 1e6, best.as_secs_f64() * 1e6);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = Path::new(&args[0]);
    let threads: usize = args.get(1).map_or(2, |t| t.parse().unwrap());
    let cfg = SlmConfig::from_release_json(&std::fs::read_to_string(dir.join("config.json")).unwrap()).unwrap();
    let slm = Slm::load(&cfg, &dir.join("model.safetensors"), threads).unwrap();
    let mut s = 12345u64;
    let ids: Vec<u32> = (0..60)
        .map(|_| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            6 + ((s >> 33) as u32 % 50_000)
        })
        .collect();
    let (_, state) = slm.last_logits(&ids, None).unwrap();
    let n = 200;
    println!("{} threads, vocabulary {}", slm.threads(), cfg.vocab);
    time("model: one step (logits + log-softmax + copy)", n, || slm.last_logprobs(&[1234], Some(&state)).unwrap());
    let (body, out, _) = slm.timed_step(&[1234], Some(&state)).unwrap();
    println!(
        "{:44} body {:.1} us, output layer {:.1} us",
        "model: one step, timed apart (last)",
        body.as_secs_f64() * 1e6,
        out.as_secs_f64() * 1e6
    );
    let (logits, _) = slm.last_logits(&[1234], Some(&state)).unwrap();
    time("log_softmax", n, || {
        let mut r = logits.clone();
        log_softmax(&mut r);
        r
    });
    let mut lp = logits.clone();
    log_softmax(&mut lp);
    time("copy of a row (what a clone costs)", n, || lp.clone());
    time("vocab::spread (exp of the row, into an Arc)", n, || spread(&lp, Some(151643)));
    let (p, unk) = spread(&lp, Some(151643));
    time("rows::argmax", n, || argmax(&p));
    let allowed: Vec<u32> = (0..p.len() as u32).step_by(7).collect();
    time(&format!("rows::sum_at over {} ids", allowed.len()), n, || sum_at(&p, &allowed));
    let few: Vec<u32> = (0..p.len() as u32).step_by(997).collect();
    time(&format!("rows::sum_at over {} ids", few.len()), n, || sum_at(&p, &few));
    let top: Vec<(u32, f32)> = (0..1000u32).map(|i| (i * 31, -6.0 - i as f32 * 0.002)).collect();
    time("llm::dense_from_top (1000 of the top, tail)", n, || dense_from_top(&top, p.len(), Some(&p)));
    let q = dense_from_top(&top, p.len(), Some(&p));
    time("mix::gate_features (entropy of two rows)", n, || gate_features(&q, &p, unk, 12, 1.0));
    time("mix::linear", n, || linear(&q, &p, 0.4));
}
