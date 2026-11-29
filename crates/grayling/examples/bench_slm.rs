//! The small model's speed: `cargo run --release --example bench_slm -- <release folder> [threads...]`
//! (a prompt of 250 tokens, one token after a 250-token state with the body and the output layer apart, load time, memory).

use std::path::Path;
use std::time::{Duration, Instant};

use grayling::config::SlmConfig;
use grayling::slm::Slm;

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn ms(d: Duration) -> String {
    format!("{:8.2} ms", d.as_secs_f64() * 1e3)
}

fn status() -> String {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let pick = |k: &str| {
        s.lines()
            .find(|l| l.starts_with(k))
            .map(|l| l.split_whitespace().nth(1).unwrap_or("?").parse::<u64>().unwrap_or(0) / 1024)
            .unwrap_or(0)
    };
    format!("RSS {} MB (anon {} MB, file {} MB)", pick("VmRSS"), pick("RssAnon"), pick("RssFile"))
}

fn prompt(n: usize, vocab: usize) -> Vec<u32> {
    let mut s = 12345u64;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            6 + ((s >> 33) as usize % (vocab.min(50_000) - 6)) as u32
        })
        .collect()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = args.next().expect("a release folder");
    let threads: Vec<usize> = args.map(|a| a.parse().unwrap()).collect();
    let threads = if threads.is_empty() { vec![1, 2, 4] } else { threads };
    let dir = Path::new(&folder);
    let cfg = SlmConfig::from_release_json(&std::fs::read_to_string(dir.join("config.json")).unwrap()).unwrap();
    let weights = dir.join("model.safetensors");
    println!("simd: {}; at start {}", grayling::simd::isa().name(), status());
    let reps: usize = std::env::var("REPS").ok().and_then(|v| v.parse().ok()).unwrap_or(15);
    let ids = prompt(250, cfg.vocab);
    for &th in &threads {
        let t0 = Instant::now();
        let m = Slm::load(&cfg, &weights, th).unwrap();
        let load = t0.elapsed();
        let just_loaded = status();
        let (_, _, st) = m.timed_step(&[1, 5], None).unwrap(); // first use pages the file in
        let _ = st;
        let after_load = status();
        let mut prompt_t = Vec::new();
        let mut state = None;
        for _ in 0..reps {
            let t = Instant::now();
            let (l, st) = m.last_logits(&ids, None).unwrap();
            prompt_t.push(t.elapsed());
            std::hint::black_box(&l);
            state = Some(st);
        }
        let state = state.unwrap();
        let (mut body, mut out, mut total) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..reps * 4 {
            let t = Instant::now();
            let (b, o, _) = m.timed_step(&[6 + i as u32], Some(&state)).unwrap();
            total.push(t.elapsed());
            body.push(b);
            out.push(o);
        }
        let t = Instant::now();
        let _ = m.last_logprobs(&[7], Some(&state)).unwrap();
        let lp = t.elapsed();
        println!(
            "threads {th}: load {} | prompt 250: {} | one token after 250: {} (body {}, output {}) | with log-softmax {} | {}",
            ms(load),
            ms(median(prompt_t)),
            ms(median(total)),
            ms(median(body)),
            ms(median(out)),
            ms(lp),
            after_load
        );
        println!("           memory just after loading: {just_loaded}; after the first tokens: {after_load}");
    }
    let a = Slm::load(&cfg, &weights, 2).unwrap();
    let b = Slm::load(&cfg, &weights, 2).unwrap();
    let _ = a.last_logits(&ids, None).unwrap();
    let _ = b.last_logits(&ids, None).unwrap();
    println!(
        "two models loaded and used: {} (each mapping counts the pages it touched; the two of one file are one copy in the page cache)",
        status()
    );
}
