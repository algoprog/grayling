//! The tokenizer on the 1,000 texts of `dev/real/tokens.json`: whether every token id is the Python's, and how long it takes (the best
//! of five rounds). Used to compare the regex engines of the `tokenizers` crate (onig, in C; fancy-regex, in Rust).
//!
//! `GRAYLING_REAL=<folder of tokens.json> GRAYLING_MODEL=<release folder> cargo run --release -p grayling --example bench_tokens`

use std::path::PathBuf;
use std::time::Instant;

use serde_json::Value;
use tokenizers::Tokenizer;

fn main() {
    let (Some(real), Some(model)) = (std::env::var_os("GRAYLING_REAL"), std::env::var_os("GRAYLING_MODEL")) else {
        eprintln!("set GRAYLING_REAL (the folder of tokens.json) and GRAYLING_MODEL (a release folder)");
        std::process::exit(2);
    };
    let want: Value = serde_json::from_str(&std::fs::read_to_string(PathBuf::from(real).join("tokens.json")).unwrap()).unwrap();
    let t0 = Instant::now();
    let tok = Tokenizer::from_file(PathBuf::from(model).join("tokenizer.json")).unwrap();
    println!("loaded the tokenizer in {:?}", t0.elapsed());
    let cases = want["encode"].as_array().unwrap();
    let mut bad = 0;
    for e in cases {
        let ids: Vec<u32> = e[1].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect();
        if tok.encode(e[0].as_str().unwrap(), false).unwrap().get_ids() != ids {
            bad += 1;
        }
    }
    let mut best = f64::MAX;
    for _ in 0..5 {
        let t = Instant::now();
        for e in cases {
            std::hint::black_box(tok.encode(e[0].as_str().unwrap(), false).unwrap());
        }
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    let chars: usize = cases.iter().map(|e| e[0].as_str().unwrap().chars().count()).sum();
    println!(
        "{} texts ({chars} characters): {bad} with other token ids; best of 5: {best:.2} ms ({:.1} µs a text)",
        cases.len(),
        best * 1000.0 / cases.len() as f64
    );
}
