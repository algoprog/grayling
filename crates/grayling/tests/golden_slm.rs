//! The small model against the reference numbers (`tests/golden/slm.json`, made by the Python engine on tiny random models), and its own
//! invariants: a chunk of any length after any state gives what feeding the tokens one at a time gives, a state is never changed, the
//! runner reads nothing twice. With `GRAYLING_REAL` and `GRAYLING_MODEL` set it is also checked on the real model (see `real_model`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use grayling::Error;
use grayling::config::SlmConfig;
use grayling::slm::{Slm, SlmRunner, State, log_softmax};
use serde_json::Value;

const SPECIALS: u32 = 6;

fn golden() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn config_of(folder: &str) -> SlmConfig {
    let text = std::fs::read_to_string(golden().join(folder).join("config.json")).unwrap();
    SlmConfig::from_release_json(&text).unwrap()
}

fn load(folder: &str, threads: usize) -> Slm {
    Slm::load(&config_of(folder), &golden().join(folder).join("model.safetensors"), threads).unwrap()
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    let mut worst = 0f32;
    for (x, y) in a.iter().zip(b) {
        if x.is_infinite() || y.is_infinite() {
            assert_eq!(x, y, "-inf must stay -inf");
        } else {
            worst = worst.max((x - y).abs());
        }
    }
    worst
}

fn folders() -> Vec<String> {
    ["tiny", "shape-k1", "shape-plain", "shape-tf", "shape-window"].map(String::from).to_vec()
}

fn ids_of(v: &Value) -> Vec<u32> {
    v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect()
}

fn row_of(v: &Value) -> Vec<f32> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().map_or(f32::NEG_INFINITY, |f| f as f32)).collect()
}

#[test]
fn matches_the_python_logits() {
    let reference: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(golden().join("slm.json")).unwrap()).unwrap();
    assert!(!reference.is_empty());
    for threads in [1, 3] {
        let mut worst = 0f32;
        for entry in &reference {
            let folder = entry["folder"].as_str().unwrap();
            let model = load(folder, threads);
            let mut state: Option<State> = None;
            for chunk in entry["chunks"].as_array().unwrap() {
                let (logits, st) = model.last_logits(&ids_of(&chunk["ids"]), state.as_ref()).unwrap();
                let want = row_of(&chunk["logits"]);
                let diff = max_diff(&logits, &want);
                assert!(diff < 2e-4, "{folder} (threads {threads}): {diff}");
                worst = worst.max(diff);
                state = Some(st);
            }
        }
        println!("golden slm.json, threads {threads}: the largest difference is {worst:e}");
    }
}

fn tokens(n: usize, vocab: usize, seed: usize) -> Vec<u32> {
    (0..n).map(|i| SPECIALS + ((i * 7 + seed * 13 + i * i) % (vocab - SPECIALS as usize)) as u32).collect()
}

#[test]
fn a_chunk_of_any_length_equals_the_tokens_one_by_one() {
    for folder in folders() {
        let cfg = config_of(&folder);
        let model = load(&folder, 1);
        let n = (if folder == "tiny" { 300 } else { 100 }).min(cfg.max_len - 1); // more than a few blocks of the cache; 300 also takes the packed products
        let ids = tokens(n, cfg.vocab, 1);
        // one token at a time
        let mut st = model.init_state();
        let mut last = Vec::new();
        for &id in &ids {
            let (l, s) = model.last_logits(&[id], Some(&st)).unwrap();
            last = l;
            st = s;
        }
        // all at once, and in chunks of 2, 3, 5, 8, 13 (so a chunk is longer than the convolution, shorter than the window, and so on)
        let (all, st_all) = model.last_logits(&ids, None).unwrap();
        assert!(max_diff(&all, &last) < 1e-4, "{folder}: one chunk vs one by one: {}", max_diff(&all, &last));
        assert_eq!(st_all.len(), n);
        for sizes in [
            [2usize, 3, 5, 8, 13, 9],
            [13, 1, 1, 7, 2, 16],
            [1, 39, 0, 0, 0, 0],
            [40, 33, 17, 4, 3, 2],
            [64, 1, 20, 14, 0, 0],
            [150, 150, 0, 0, 0, 0],
        ] {
            let (mut pos, mut state, mut row) = (0, None::<State>, Vec::new());
            for s in sizes {
                if s == 0 || pos + s > n {
                    continue;
                }
                let (l, st) = model.last_logits(&ids[pos..pos + s], state.as_ref()).unwrap();
                pos += s;
                row = l;
                state = Some(st);
            }
            let rest = &ids[pos..];
            if !rest.is_empty() {
                row = model.last_logits(rest, state.as_ref()).unwrap().0;
            }
            assert!(max_diff(&row, &last) < 1e-4, "{folder} chunks {sizes:?}: {}", max_diff(&row, &last));
        }
        // the state continues the same way after either route
        let (next_a, _) = model.last_logits(&[SPECIALS + 3, SPECIALS + 9], Some(&st)).unwrap();
        let (next_b, _) = model.last_logits(&[SPECIALS + 3, SPECIALS + 9], Some(&st_all)).unwrap();
        assert!(max_diff(&next_a, &next_b) < 1e-4, "{folder}");
    }
}

#[test]
fn a_state_is_not_changed_and_can_be_used_twice() {
    for folder in folders() {
        let cfg = config_of(&folder);
        let model = load(&folder, 1);
        let ids = tokens(70.min(cfg.max_len - 8), cfg.vocab, 2);
        let (_, st) = model.last_logits(&ids, None).unwrap();
        let copy = st.clone();
        let (a, sa) = model.last_logits(&[SPECIALS + 1], Some(&st)).unwrap();
        let (b, sb) = model.last_logits(&[SPECIALS + 1], Some(&st)).unwrap();
        assert_eq!(a, b, "{folder}: the same state twice");
        let (c, _) = model.last_logits(&[SPECIALS + 5, SPECIALS + 6], Some(&st)).unwrap();
        let (a2, _) = model.last_logits(&[SPECIALS + 1], Some(&st)).unwrap();
        assert_eq!(a, a2, "{folder}: a step on it did not change it");
        assert_eq!((st.len(), copy.len(), sa.len(), sb.len()), (ids.len(), ids.len(), ids.len() + 1, ids.len() + 1));
        let (d, _) = model.last_logits(&[SPECIALS + 5, SPECIALS + 6], Some(&copy)).unwrap();
        assert_eq!(c, d);
        // two steps from the same state go different ways
        let (e, _) = model.last_logits(&[SPECIALS + 2], Some(&st)).unwrap();
        assert!(max_diff(&a, &e) > 1e-4 || cfg.vocab < 10);
    }
}

#[test]
fn threads_do_not_change_the_numbers() {
    let cfg = config_of("tiny");
    let ids = tokens(120.min(cfg.max_len - 1), cfg.vocab, 3);
    let one = load("tiny", 1);
    let (a, _) = one.last_logits(&ids, None).unwrap();
    for threads in [2, 4, 0] {
        let many = load("tiny", threads);
        let (b, _) = many.last_logits(&ids, None).unwrap();
        assert!(max_diff(&a, &b) < 1e-4, "threads {threads}");
        // two callers at once share the pool without a mix-up
        let many = Arc::new(many);
        let handles: Vec<_> = (0..4)
            .map(|i| {
                let m = many.clone();
                let ids = tokens(30 + i * 20, cfg.vocab, i);
                std::thread::spawn(move || (ids.clone(), m.last_logits(&ids, None).unwrap().0))
            })
            .collect();
        for h in handles {
            let (ids, got) = h.join().unwrap();
            let (want, _) = one.last_logits(&ids, None).unwrap();
            assert!(max_diff(&got, &want) < 1e-4);
        }
    }
    assert_eq!(load("tiny", 1).threads(), 1);
}

#[test]
fn owned_bytes_and_a_misaligned_file_give_the_same_numbers() {
    let cfg = config_of("shape-window");
    let bytes = std::fs::read(golden().join("shape-window/model.safetensors")).unwrap();
    let mapped = load("shape-window", 1);
    let owned = Slm::from_bytes(&cfg, bytes.clone(), 1).unwrap();
    // the same file with its header padded so that the data starts on an odd 2-byte boundary: every tensor is copied
    let n = u64::from_le_bytes(bytes[..8].try_into().unwrap()) as usize;
    let header = String::from_utf8(bytes[8..8 + n].to_vec()).unwrap();
    let mut padded = header.trim_end().to_string();
    while (8 + padded.len()) % 4 != 2 {
        padded.push(' ');
    }
    let mut shifted = Vec::new();
    shifted.extend_from_slice(&(padded.len() as u64).to_le_bytes());
    shifted.extend_from_slice(padded.as_bytes());
    shifted.extend_from_slice(&bytes[8 + n..]);
    let copied = Slm::from_bytes(&cfg, shifted, 1).unwrap();
    let ids = tokens(30, cfg.vocab, 4);
    let (a, _) = mapped.last_logits(&ids, None).unwrap();
    assert_eq!(a, owned.last_logits(&ids, None).unwrap().0);
    assert_eq!(a, copied.last_logits(&ids, None).unwrap().0);
}

#[test]
fn two_models_can_be_loaded_at_once() {
    let (a, b) = (load("tiny", 2), load("shape-tf", 2));
    let ids = tokens(10, 90, 5);
    let (la, _) = a.last_logits(&ids, None).unwrap();
    let (lb, _) = b.last_logits(&ids, None).unwrap();
    assert_eq!((la.len(), lb.len()), (430, 90));
    assert!(max_diff(&la, &load("tiny", 1).last_logits(&ids, None).unwrap().0) < 1e-5);
}

#[test]
fn the_specials_that_are_never_predicted_are_minus_infinity() {
    let model = load("tiny", 1);
    let (logits, _) = model.last_logits(&[1, 5, 40, 41], None).unwrap();
    for i in [1usize, 3, 4, 5] {
        assert_eq!(logits[i], f32::NEG_INFINITY);
    }
    assert!(logits[0].is_finite() && logits[2].is_finite());
    let (lp, _) = model.last_logprobs(&[1, 5, 40, 41], None).unwrap();
    let total: f64 = lp.iter().map(|v| (*v as f64).exp()).sum();
    assert!((total - 1.0).abs() < 1e-5);
    let mut again = logits.clone();
    log_softmax(&mut again);
    assert_eq!(again, lp);
}

#[test]
fn bad_input_is_an_error_not_a_panic() {
    let model = load("shape-k1", 1);
    let max = model.config().max_len;
    let too_long = tokens(max + 1, 90, 0);
    assert!(matches!(model.last_logits(&too_long, None), Err(Error::Request(_))));
    let (_, st) = model.last_logits(&tokens(max - 1, 90, 0), None).unwrap();
    assert!(model.last_logits(&[7], Some(&st)).is_ok());
    assert!(matches!(model.last_logits(&[7, 8], Some(&st)), Err(Error::Request(m)) if m.contains("max_len")));
    assert!(matches!(model.last_logits(&[], None), Err(Error::Request(_))));
    assert!(matches!(model.last_logits(&[90], None), Err(Error::Request(_))));
    // a state of another model
    let other = load("tiny", 1);
    let (_, foreign) = other.last_logits(&[7], None).unwrap();
    assert!(matches!(model.last_logits(&[7], Some(&foreign)), Err(Error::Request(_))));
}

/// The golden file with a tensor taken out or given the wrong shape.
fn broken(folder: &str, edit: impl Fn(&str, &mut Vec<usize>) -> bool) -> Vec<u8> {
    use safetensors::tensor::{TensorView, serialize};
    let bytes = std::fs::read(golden().join(folder).join("model.safetensors")).unwrap();
    let st = safetensors::SafeTensors::deserialize(&bytes).unwrap();
    let mut items = Vec::new();
    for (name, t) in st.tensors() {
        let mut shape = t.shape().to_vec();
        if edit(&name, &mut shape) {
            items.push((
                name,
                TensorView::new(t.dtype(), shape, t.data())
                    .unwrap_or_else(|_| TensorView::new(t.dtype(), t.shape().to_vec(), t.data()).unwrap()),
            ));
        }
    }
    serialize(items, None).unwrap()
}

#[test]
fn weights_that_do_not_fit_name_the_first_problem() {
    let cfg = config_of("tiny");
    let err =
        Slm::from_bytes(&cfg, broken("tiny", |n, _| n != "blocks.2.mixer.q_proj.weight" && n != "blocks.3.n2.weight"), 1).err().unwrap();
    assert!(matches!(&err, Error::Model(m) if m.contains("blocks.2.mixer.q_proj.weight") && m.contains("missing")), "{err}");
    let err = Slm::from_bytes(&cfg, broken("tiny", |n, s| n != "embed.weight" || (s.reverse(), true).1), 1).err().unwrap();
    assert!(matches!(&err, Error::Model(m) if m.contains("embed.weight")), "{err}");
    let err = Slm::from_bytes(&cfg, broken("tiny", |n, _| n != "emb_proj.weight"), 1).err().unwrap();
    assert!(matches!(&err, Error::Model(m) if m.contains("emb_proj.weight")), "{err}");
    let err = Slm::from_bytes(&cfg, b"not a model".to_vec(), 1).err().unwrap();
    assert!(matches!(err, Error::Model(_)));
    // a configuration that does not match the file
    let other = config_of("shape-tf");
    assert!(matches!(Slm::from_bytes(&other, std::fs::read(golden().join("tiny/model.safetensors")).unwrap(), 1), Err(Error::Model(_))));
    assert!(matches!(Slm::load(&cfg, Path::new("/nonexistent/model.safetensors"), 1), Err(Error::Model(_))));
}

// ---- the runner ----------------------------------------------------------------------------------------------------------------------

fn runner() -> (SlmRunner, Arc<Slm>) {
    let model = Arc::new(load("tiny", 2));
    (SlmRunner::new(model.clone()), model)
}

fn fresh_row(model: &Arc<Slm>, ids: &[u32]) -> Arc<[f32]> {
    let mut r = SlmRunner::new(model.clone());
    r.prepare(ids).unwrap();
    r.base_row().unwrap().clone()
}

fn same_row(a: &[f32], b: &[f32]) {
    assert!(max_diff(a, b) < 1e-4);
}

fn ctx_a() -> Vec<u32> {
    vec![1, 5, SPECIALS + 10, SPECIALS + 11, SPECIALS + 12]
}
fn ctx_b() -> Vec<u32> {
    let mut b = ctx_a();
    b.extend([SPECIALS + 13, SPECIALS + 14]);
    b
}
fn ctx_c() -> Vec<u32> {
    vec![1, 4, SPECIALS + 20, SPECIALS + 21]
}

#[test]
fn a_context_is_read_once_whatever_comes_after() {
    let (mut r, model) = runner();
    let (a, b, c) = (ctx_a(), ctx_b(), ctx_c());
    r.prepare(&a).unwrap();
    assert_eq!(r.fed, a.len());
    same_row(r.base_row().unwrap(), &fresh_row(&model, &a));
    r.prepare(&b).unwrap(); // longer: only the new tokens
    assert_eq!(r.fed, b.len());
    same_row(r.base_row().unwrap(), &fresh_row(&model, &b));
    r.prepare(&a).unwrap(); // back: none
    assert_eq!((r.fed, &r.ids), (b.len(), &a));
    same_row(r.base_row().unwrap(), &fresh_row(&model, &a));
    r.prepare(&c).unwrap(); // another: all of it
    assert_eq!(r.fed, b.len() + c.len());
    same_row(r.base_row().unwrap(), &fresh_row(&model, &c));
    r.prepare(&b).unwrap(); // the second: still kept
    assert_eq!(r.fed, b.len() + c.len());
    let mut more = b.clone();
    more.push(SPECIALS + 15);
    r.prepare(&more).unwrap();
    assert_eq!(r.fed, b.len() + c.len() + 1);
    same_row(r.base_row().unwrap(), &fresh_row(&model, &more));
}

#[test]
fn the_same_context_again_reads_nothing_and_keeps_the_steps() {
    let (mut r, _) = runner();
    r.prepare(&ctx_a()).unwrap();
    r.logprobs(&[SPECIALS + 30]).unwrap();
    assert_eq!(r.step_paths().len(), 2);
    let fed = r.fed;
    r.prepare(&ctx_a()).unwrap();
    assert_eq!(r.fed, fed);
    assert_eq!(r.step_paths().len(), 2, "the next letter of a word asks for the same paths again");
    r.logprobs(&[SPECIALS + 30]).unwrap();
    assert_eq!(r.fed, fed, "and finds them made");
    // another context starts them again
    r.prepare(&ctx_c()).unwrap();
    assert_eq!(r.step_paths(), vec![Vec::<u32>::new()]);
}

#[test]
fn the_steps_kept_are_bounded() {
    let (mut r, _) = runner();
    r.prepare(&ctx_a()).unwrap();
    for i in 0..40u32 {
        r.logprobs(&[SPECIALS + i]).unwrap();
    }
    assert!(r.step_paths().len() <= 26, "{}", r.step_paths().len());
}

#[test]
fn at_gives_a_runner_of_its_own_and_leaves_this_ones_context() {
    let (mut r, model) = runner();
    let (a, c) = (ctx_a(), ctx_c());
    r.prepare(&a).unwrap();
    let row = r.base_row().unwrap().clone();
    let mut other = r.at(&c).unwrap();
    assert_eq!(r.ids, a);
    assert!(Arc::ptr_eq(r.base_row().unwrap(), &row));
    assert_eq!(other.ids, c);
    same_row(other.base_row().unwrap(), &fresh_row(&model, &c));
    assert_eq!(r.fed, a.len() + c.len(), "what it read counts here too");
    let step = other.logprobs(&[SPECIALS + 30]).unwrap();
    assert_eq!(step.len(), row.len());
    assert_eq!(r.step_paths(), vec![Vec::<u32>::new()], "its steps are not this one's");
    same_row(&r.logprobs(&[]).unwrap(), &row);
}

#[test]
fn at_reads_from_what_is_kept_and_remembers_what_it_made() {
    let (mut r, model) = runner();
    let (a, b) = (ctx_a(), ctx_b());
    r.prepare(&a).unwrap();
    let longer = r.at(&b).unwrap();
    assert_eq!(r.fed, a.len() + (b.len() - a.len()), "only the two new tokens");
    same_row(longer.base_row().unwrap(), &fresh_row(&model, &b));
    assert!(r.has_past(&b), "the next request often asks for it again");
    let fed = r.fed;
    let again = r.at(&b).unwrap();
    assert_eq!(r.fed, fed);
    same_row(again.base_row().unwrap(), longer.base_row().unwrap());
    let same = r.at(&a).unwrap(); // the context of this one itself
    assert_eq!(r.fed, fed);
    same_row(same.base_row().unwrap(), r.base_row().unwrap());
    r.prepare(&b).unwrap(); // and this one goes there without reading
    assert_eq!(r.fed, fed);
}

#[test]
fn no_more_than_the_past_contexts_are_kept() {
    let (mut r, _) = runner();
    let ctx = |k: u32| vec![1, 5, SPECIALS + 40 + k];
    for k in 0..10 {
        r.prepare(&ctx(k)).unwrap();
    }
    assert!(r.past_len() <= 6);
    assert!(!r.has_past(&ctx(0)), "the oldest went");
    assert!(r.has_past(&ctx(8)));
    let fed = r.fed;
    r.prepare(&ctx(0)).unwrap(); // one that went is read again
    assert!(r.fed > fed);
    for k in 0..10 {
        r.at(&[1, 4, SPECIALS + 60 + k]).unwrap();
    }
    assert!(r.past_len() <= 6);
}

#[test]
fn steps_extend_the_context_and_match_reading_it_whole() {
    let (mut r, model) = runner();
    let a = ctx_a();
    r.prepare(&a).unwrap();
    let path = [SPECIALS + 31, SPECIALS + 32, SPECIALS + 33];
    let deep = r.logprobs(&path).unwrap(); // makes the steps before it
    assert_eq!(r.fed, a.len() + 3);
    let mut whole = a.clone();
    whole.extend(path);
    same_row(&deep, &fresh_row(&model, &whole));
    assert_eq!(r.logprobs(&path[..2]).unwrap().len(), deep.len());
    assert_eq!(r.fed, a.len() + 3, "kept");
    let sib = r.logprobs(&[SPECIALS + 31, SPECIALS + 34]).unwrap();
    assert_eq!(r.fed, a.len() + 4, "one more token");
    assert!(max_diff(&sib, &deep) > 1e-4);
    assert!(SlmRunner::new(model).logprobs(&[SPECIALS]).is_err(), "no context yet");
}

// ---- the real model (this computer only) -------------------------------------------------------------------------------------------

/// Set `GRAYLING_REAL=…/dev/real` (the Python engine's numbers) and `GRAYLING_MODEL=…` (a release folder of grayling-49m) to run it.
#[test]
fn real_model() {
    let (Ok(real), Ok(model)) = (std::env::var("GRAYLING_REAL"), std::env::var("GRAYLING_MODEL")) else {
        eprintln!("skipped: GRAYLING_REAL and GRAYLING_MODEL are not set");
        return;
    };
    let cfg = SlmConfig::from_release_json(&std::fs::read_to_string(Path::new(&model).join("config.json")).unwrap()).unwrap();
    let reference: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(Path::new(&real).join("slm.json")).unwrap()).unwrap();
    for threads in [1, 4] {
        let slm = Slm::load(&cfg, &Path::new(&model).join("model.safetensors"), threads).unwrap();
        let (mut worst_logit, mut worst_lse) = (0f64, 0f64);
        for (n, entry) in reference.iter().enumerate() {
            let ids = ids_of(&entry["ids"]);
            let (logits, _) = slm.last_logits(&ids, None).unwrap();
            let top = ids_of(&entry["top"]);
            let want = row_of(&entry["logits"]);
            let mut order: Vec<usize> = (0..logits.len()).filter(|&i| logits[i].is_finite()).collect();
            order.sort_by(|&a, &b| logits[b].total_cmp(&logits[a]).then(a.cmp(&b)));
            // the same top tokens in the same order, but for ties: groups of reference values within 1e-4 may be in any order
            let mut i = 0;
            while i < top.len() {
                let mut j = i + 1;
                while j < top.len() && (want[j - 1] - want[j]).abs() <= 1e-4 {
                    j += 1;
                }
                if j < top.len() {
                    let mut a: Vec<u32> = top[i..j].to_vec();
                    let mut b: Vec<u32> = order[i..j].iter().map(|&x| x as u32).collect();
                    a.sort();
                    b.sort();
                    assert_eq!(a, b, "context {n}, threads {threads}: ranks {i}..{j}");
                }
                i = j;
            }
            for (k, &id) in top.iter().enumerate() {
                let d = (logits[id as usize] - want[k]).abs() as f64;
                assert!(d < 1e-3, "context {n}, token {id}: {} vs {}", logits[id as usize], want[k]);
                worst_logit = worst_logit.max(d);
            }
            let m = logits.iter().cloned().filter(|v| v.is_finite()).fold(f32::MIN, f32::max) as f64;
            let lse = m + logits.iter().filter(|v| v.is_finite()).map(|v| (*v as f64 - m).exp()).sum::<f64>().ln();
            let d = (lse - entry["logsumexp"].as_f64().unwrap()).abs();
            assert!(d < 1e-3, "context {n}: logsumexp {lse} vs {}", entry["logsumexp"]);
            worst_lse = worst_lse.max(d);
        }
        println!(
            "real model, threads {threads}: {} contexts, largest logit difference {worst_logit:e}, logsumexp {worst_lse:e}",
            reference.len()
        );
    }
}

/// The threads sleep when there is nothing to do (a pool that spun would show as CPU time while the test only waits).
#[test]
#[cfg(target_os = "linux")]
fn the_pool_does_not_spin() {
    fn cpu_ticks() -> u64 {
        let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
        let rest = &stat[stat.rfind(')').unwrap() + 2..];
        let f: Vec<&str> = rest.split_whitespace().collect();
        f[11].parse::<u64>().unwrap() + f[12].parse::<u64>().unwrap() // utime + stime
    }
    let model = load("tiny", 4);
    let ids = tokens(100, 430, 6);
    for _ in 0..20 {
        model.last_logits(&ids, None).unwrap();
    }
    let before = cpu_ticks();
    std::thread::sleep(std::time::Duration::from_millis(600));
    let spent = cpu_ticks() - before; // 1/100 s units; other tests of this binary may run, so the limit is loose
    assert!(spent < 30, "{spent} ticks of CPU in 0.6 s of waiting");
}

#[test]
fn a_batch_of_steps_gives_what_one_step_each_gives() {
    for folder in folders() {
        for threads in [1, 3] {
            let slm = load(&folder, threads);
            let vocab = config_of(&folder).vocab as u32;
            // contexts of different lengths, so that the sequences' positions and states differ
            let contexts: Vec<Vec<u32>> =
                (0..7u32).map(|i| (0..(3 + 5 * i)).map(|j| SPECIALS + (i * 7 + j * 3) % (vocab - SPECIALS)).collect()).collect();
            let states: Vec<State> = contexts.iter().map(|c| slm.last_logprobs(c, None).unwrap().1).collect();
            let toks: Vec<u32> = (0..7u32).map(|i| SPECIALS + (i * 11 + 2) % (vocab - SPECIALS)).collect();
            for n in [2usize, 3, 5, 7] {
                let refs: Vec<&State> = states[..n].iter().collect();
                let many = slm.step_many(&toks[..n], &refs).unwrap();
                assert_eq!(many.len(), n);
                for (i, (row, st)) in many.iter().enumerate() {
                    let (one, st1) = slm.last_logprobs(&toks[i..i + 1], Some(&states[i])).unwrap();
                    assert!(max_diff(row, &one) < 2e-5, "{folder} threads {threads} n {n} row {i}: {}", max_diff(row, &one));
                    assert_eq!(st.len(), st1.len());
                    // the new states carry on the same way
                    let next = SPECIALS + 5;
                    let a = slm.last_logprobs(&[next], Some(st)).unwrap().0;
                    let b = slm.last_logprobs(&[next], Some(&st1)).unwrap().0;
                    assert!(
                        max_diff(&a, &b) < 2e-5,
                        "{folder} threads {threads} n {n}: the state after row {i} differs: {}",
                        max_diff(&a, &b)
                    );
                }
            }
        }
    }
}

#[test]
fn the_runner_makes_many_paths_alike() {
    let slm = Arc::new(load("tiny", 2));
    let ctx: Vec<u32> = (0..12).map(|i| SPECIALS + (i * 5) % 40).collect();
    let paths: Vec<Vec<u32>> = vec![vec![], vec![9], vec![9, 12], vec![20], vec![9, 12, 30], vec![21, 4], vec![9]];
    let mut a = SlmRunner::new(slm.clone());
    a.prepare(&ctx).unwrap();
    let many = a.logprobs_many(&paths).unwrap();
    let mut b = SlmRunner::new(slm);
    b.prepare(&ctx).unwrap();
    for (p, row) in paths.iter().zip(&many) {
        let one = b.logprobs(p).unwrap();
        assert!(max_diff(row, &one) < 2e-5, "{p:?}: {}", max_diff(row, &one));
    }
}
