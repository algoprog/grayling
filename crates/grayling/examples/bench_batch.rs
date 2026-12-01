//! What a batch of steps costs: `cargo run --release --example bench_batch -- <release folder> [threads...]`
//! (one token after each of B states that share a 40-token context, B = 1, 2, 4, 8: milliseconds for the batch and for each row).

use std::path::Path;
use std::time::Instant;

use grayling::config::SlmConfig;
use grayling::slm::{Slm, State};

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("a release folder");
    let threads: Vec<usize> = args.map(|a| a.parse().expect("a thread count")).collect();
    let text = std::fs::read_to_string(Path::new(&dir).join("config.json")).unwrap();
    let cfg = SlmConfig::from_release_json(&text).unwrap();
    for t in if threads.is_empty() { vec![4] } else { threads } {
        let slm = Slm::load(&cfg, &Path::new(&dir).join("model.safetensors"), t).unwrap();
        let ctx: Vec<u32> = (0..40).map(|i| 6 + (i * 977) % 40000).collect();
        let (_, base) = slm.last_logprobs(&ctx, None).unwrap();
        for b in [1usize, 2, 3, 4, 6, 8] {
            let toks: Vec<u32> = (0..b as u32).map(|i| 6 + (i * 3331) % 40000).collect();
            let states: Vec<&State> = (0..b).map(|_| &base).collect();
            for _ in 0..3 {
                slm.step_many(&toks, &states).unwrap();
            }
            let mut v = Vec::new();
            for _ in 0..30 {
                let t0 = Instant::now();
                slm.step_many(&toks, &states).unwrap();
                v.push(t0.elapsed().as_secs_f64() * 1e3);
            }
            v.sort_by(|a, b| a.total_cmp(b));
            println!("threads {t} batch {b}: median {:.2} ms, {:.2} ms a row", v[15], v[15] / b as f64);
        }
    }
}
