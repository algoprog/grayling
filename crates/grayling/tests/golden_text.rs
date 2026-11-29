//! The text, token and decoding modules against the Python engine's numbers (tests/golden/*.json), and against the real tokenizer
//! when this computer has it (GRAYLING_REAL and GRAYLING_MODEL).

use std::collections::HashMap;
use std::path::PathBuf;

use grayling::Surface;
use grayling::decode::{Decoded, Marg, decode, marginal, next_word_text, text_after};
use grayling::infill::{DIRECTLY, fitting, nbest};
use grayling::rows::{Row, Rows};
use grayling::text::{is_space, nfc};
use grayling::tokbytes::{PrefixIndex, TokenBytes, end_token_ids, starts_with_whitespace};
use grayling::vocab::{build_prefix, last_words, prefix_from_ids, split_typed};
use serde_json::Value;
use tokenizers::Tokenizer;

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn load(name: &str) -> Value {
    let text = std::fs::read_to_string(golden_dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_str(&text).unwrap()
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn ids(v: &Value) -> Vec<u32> {
    v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect()
}

fn near(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() <= 1e-6 * a.abs().max(b.abs()) + 1e-300, "{what}: {a} against {b}");
}

fn sorted(v: &[u32]) -> Vec<u32> {
    let mut v = v.to_vec();
    v.sort_unstable();
    v
}

fn surface(s: &str) -> Surface {
    match s {
        "chat" => Surface::Chat,
        "doc" => Surface::Doc,
        _ => Surface::Text,
    }
}

#[test]
fn vocab_and_text() {
    let g = load("vocab.json");
    for e in g["nfc"].as_array().unwrap() {
        assert_eq!(nfc(e[0].as_str().unwrap()), e[1].as_str().unwrap());
    }
    for e in g["split"].as_array().unwrap() {
        let (a, b) = split_typed(e[0].as_str().unwrap());
        assert_eq!((a, b), (e[1].as_str().unwrap(), e[2].as_str().unwrap()), "{:?}", e[0]);
    }
    for e in g["last"].as_array().unwrap() {
        assert_eq!(last_words(e[0].as_str().unwrap(), e[1].as_i64().unwrap()), e[2].as_str().unwrap(), "{e}");
    }
    for e in g["prefix"].as_array().unwrap() {
        let p: Vec<&str> = e[0].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
        assert_eq!(build_prefix(p[0], p[1], p[2]), e[1].as_str().unwrap());
    }
    for e in g["ids"].as_array().unwrap() {
        let got = prefix_from_ids(surface(e[0].as_str().unwrap()), &ids(&e[1]), &ids(&e[2]), &ids(&e[3]), e[4].as_u64().unwrap() as usize);
        assert_eq!(got, ids(&e[5]), "{e}");
    }
    for e in g["space"].as_array().unwrap() {
        let c = char::from_u32(e[0].as_u64().unwrap() as u32).unwrap();
        assert_eq!(is_space(c), e[1].as_bool().unwrap(), "U+{:04X}", c as u32);
    }
}

fn tiny_index() -> (Tokenizer, PrefixIndex, Value) {
    let tok = Tokenizer::from_file(golden_dir().join("tiny/tokenizer.json")).unwrap();
    let g = load("tokbytes.json");
    let n = g["bytes"].as_array().unwrap().len();
    let tb = TokenBytes::from_tokenizer(&tok, n);
    let index = PrefixIndex::new(tb, end_token_ids(&tok, n));
    (tok, index, g)
}

#[test]
fn token_bytes_and_prefix_index() {
    let (tok, ix, g) = tiny_index();
    let want = g["bytes"].as_array().unwrap();
    assert_eq!(ix.tb.len(), want.len());
    for (i, w) in want.iter().enumerate() {
        assert_eq!(ix.tb.get(i as u32), w.as_str().map(hex).as_deref(), "id {i}");
    }
    assert_eq!(ix.end_ids, ids(&g["ends"]));
    assert_eq!(ix.ends_ids, ids(&g["ends_word"]));
    let ws: Vec<u32> = (0..ix.ws_only.len() as u32).filter(|&i| ix.ws_only[i as usize]).collect();
    assert_eq!(ws, ids(&g["ws_only"]));
    assert_eq!(ix.max_len, g["max_len"].as_u64().unwrap() as usize);
    for e in g["allowed"].as_array().unwrap() {
        let r = e[0].as_str().unwrap();
        assert_eq!(sorted(&ix.allowed(r.as_bytes())), ids(&e[1]), "allowed {r:?}");
    }
    for e in g["step"].as_array().unwrap() {
        let (r, started) = (e[0].as_str().unwrap(), e[1].as_bool().unwrap());
        assert_eq!(sorted(&ix.step_allowed(r.as_bytes(), started)), ids(&e[2]), "step {r:?} {started}");
    }
    let closing = g["closing"].as_array().unwrap();
    for e in closing {
        assert_eq!(sorted(&ix.closing(&hex(e[0].as_str().unwrap()))), ids(&e[1]), "closing {}", e[0]);
    }
    assert!(ix.closing(b"no such stem").is_empty());
    for e in g["starts_ws"].as_array().unwrap() {
        assert_eq!(starts_with_whitespace(&hex(e[0].as_str().unwrap())), e[1].as_bool().unwrap(), "{e}");
    }
    for e in g["encode"].as_array().unwrap() {
        let enc = tok.encode(e[0].as_str().unwrap(), false).unwrap();
        assert_eq!(enc.get_ids(), ids(&e[1]), "{}", e[0]);
    }
}

/// The rows of one case, as the Python run read them: a row that was not read there is an error here.
struct Stored {
    map: HashMap<Vec<u32>, Row>,
}

impl Rows for Stored {
    fn row(&mut self, path: &[u32]) -> grayling::Result<Row> {
        self.map.get(path).cloned().ok_or_else(|| grayling::Error::Request(format!("no stored row for {path:?}")))
    }
}

fn stored(item: &Value) -> Stored {
    let map = item["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let row: Vec<f32> = e[1].as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect();
            (ids(&e[0]), Row::from(row))
        })
        .collect();
    Stored { map }
}

#[test]
fn decoding_marginal_and_words_in_text() {
    let (tok, ix, _) = tiny_index();
    let after = tok.encode(" the", false).unwrap().get_ids().to_vec();
    let items = load("decode.json");
    let items = items.as_array().unwrap();
    assert!(items.len() >= 20);
    let mut ended = 0;
    for item in items {
        let name = format!("{:?} {:?} sharp {}", item["context"], item["R"], item["sharp"]);
        let r = item["R"].as_str().unwrap().as_bytes();
        let mut rows = stored(item);
        let d = decode(&mut rows, &ix, r, &[], 8, None).unwrap();
        assert_eq!(d.produced, hex(item["produced"].as_str().unwrap()), "{name}");
        near(d.conf, item["conf"].as_f64().unwrap(), &format!("conf {name}"));
        assert_eq!(d.ended, item["ended"].as_bool().unwrap(), "{name}");
        assert_eq!(d.path, ids(&item["path"]), "{name}");
        assert_eq!(d.tokens, item["tokens"].as_u64().unwrap() as usize, "{name}");
        assert_eq!(d.eot, item["eot"].as_bool().unwrap(), "{name}");
        assert_eq!(text_after(&d.produced, r), item["text"].as_str().unwrap(), "{name}");
        ended += d.ended as usize;

        let marg = |rows: &mut Stored, d: &Decoded, r: &[u8], path: &[u32], m: Marg| marginal(rows, &ix, d, r, path, &m, None).unwrap();
        let std = Marg::default();
        near(marg(&mut rows, &d, r, &[], std), item["marg"].as_f64().unwrap(), &format!("marg {name}"));
        near(marg(&mut rows, &d, r, &[], Marg { budget: 0, ..std }), item["marg0"].as_f64().unwrap(), &format!("marg0 {name}"));
        let big = Marg { budget: 200, min_mass: 0.0, ..std };
        near(marg(&mut rows, &d, r, &[], big), item["marg_big"].as_f64().unwrap(), &format!("marg_big {name}"));
        for e in item["marg_theta"].as_array().unwrap() {
            let theta = e[0].as_f64().unwrap();
            near(marg(&mut rows, &d, r, &[], Marg { theta: Some(theta), ..std }), e[1].as_f64().unwrap(), &format!("theta {theta} {name}"));
        }
        if let Some(next) = item.get("next") {
            assert!(d.ended && !d.eot);
            let d2 = decode(&mut rows, &ix, b"", &d.path, 8, None).unwrap();
            assert_eq!(next_word_text(&d2.produced), next["text"].as_str().unwrap(), "next {name}");
            near(d2.conf, next["conf"].as_f64().unwrap(), &format!("next conf {name}"));
            assert_eq!(d2.path, ids(&next["path"]), "next {name}");
            near(marg(&mut rows, &d2, b"", &d.path, std), next["marg"].as_f64().unwrap(), &format!("next marg {name}"));
        }

        let words = nbest(&mut rows, &ix, r, 6, None).unwrap();
        let want = item["nbest"].as_array().unwrap();
        assert_eq!(words.len(), want.len(), "nbest {name}");
        for (w, e) in words.iter().zip(want) {
            assert_eq!(w.text, hex(e[0].as_str().unwrap()), "nbest {name}");
            near(w.chance, e[1].as_f64().unwrap(), &format!("nbest chance {name}"));
            assert_eq!(w.path, ids(&e[2]), "nbest {name}");
            near(w.top, e[3].as_f64().unwrap(), &format!("nbest top {name}"));
        }
        let fit = fitting(words, &mut rows, &after, DIRECTLY).unwrap();
        let want = item["fitting"].as_array().unwrap();
        assert_eq!(fit.len(), want.len(), "fitting {name}");
        for ((w, c), e) in fit.iter().zip(want) {
            assert_eq!(w.text, hex(e[0].as_str().unwrap()), "fitting {name}");
            near(*c, e[1].as_f64().unwrap(), &format!("fitting chance {name}"));
        }
    }
    assert!(ended > 3, "only {ended} words ended in the reference cases");
}

/// The real tokenizer's numbers, on the computer that has it.
#[test]
fn the_real_tokenizer() {
    let (Some(real), Some(model)) = (std::env::var_os("GRAYLING_REAL"), std::env::var_os("GRAYLING_MODEL")) else {
        eprintln!("skipped: GRAYLING_REAL and GRAYLING_MODEL are not set");
        return;
    };
    use sha2::{Digest, Sha256};
    let want: Value = serde_json::from_str(&std::fs::read_to_string(PathBuf::from(real).join("tokens.json")).unwrap()).unwrap();
    let model = PathBuf::from(model);
    let cfg: Value = serde_json::from_str(&std::fs::read_to_string(model.join("config.json")).unwrap()).unwrap();
    let n = cfg["llm_vocab"].as_u64().unwrap() as usize;
    let tok = Tokenizer::from_file(model.join("tokenizer.json")).unwrap();

    let t0 = std::time::Instant::now();
    let tb = TokenBytes::from_tokenizer(&tok, n);
    let t1 = t0.elapsed();
    let ix = PrefixIndex::new(tb, end_token_ids(&tok, n));
    let t2 = t0.elapsed();
    eprintln!("TokenBytes {t1:?}, PrefixIndex on top of it {:?}, together {t2:?}", t2 - t1);

    assert_eq!(ix.tb.len(), n);
    let mut h = Sha256::new();
    let mut none = 0;
    for i in 0..n as u32 {
        match ix.tb.get(i) {
            None => {
                none += 1;
                h.update([0xffu8]);
            }
            Some(b) => {
                h.update((b.len() as u16).to_le_bytes());
                h.update(b);
            }
        }
    }
    let digest: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(digest, want["sha256"].as_str().unwrap());
    assert_eq!(none, want["none"].as_u64().unwrap());
    assert_eq!(ix.ends_ids.len() as u64, want["ends_word"].as_u64().unwrap());
    assert_eq!(ix.ws_only.iter().filter(|&&w| w).count() as u64, want["ws_only"].as_u64().unwrap());
    assert_eq!(ix.max_len as u64, want["max_len"].as_u64().unwrap());

    let t = std::time::Instant::now();
    for e in want["step"].as_array().unwrap() {
        let (r, started) = (e[0].as_str().unwrap(), e[1].as_bool().unwrap());
        let got = ix.step_allowed(r.as_bytes(), started);
        let xor = got.iter().fold(0u32, |a, &b| a ^ b);
        assert_eq!((got.len() as u64, xor as u64), (e[2].as_u64().unwrap(), e[3].as_u64().unwrap()), "step {r:?} {started}");
    }
    eprintln!("the {} step sets: {:?}", want["step"].as_array().unwrap().len(), t.elapsed());

    for e in want["encode"].as_array().unwrap() {
        let enc = tok.encode(e[0].as_str().unwrap(), false).unwrap();
        assert_eq!(enc.get_ids(), ids(&e[1]), "{}", e[0]);
    }
    eprintln!("memory: TokenBytes {} bytes, TokenBytes + PrefixIndex {} bytes", ix.tb.memory(), ix.memory());
}
