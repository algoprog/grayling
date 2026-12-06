//! The Rust gate of whole-sentence correction against the Python's it was fitted with: for each of the recorded answers of the language
//! model (with the adapter) to real sentences (typed with slips, learner corpora in seven languages, FLORES, informal text), the guard's
//! verdict, the aligned edits (kind, confidence, words) and the sentence that the four settings of `gate.json` show are the same.
//! No model is needed. The file is made by tools/golden/correct_make.py from the research's runs.

use grayling::correct::gate::{self, Thresholds, Tok};
use grayling::correct::{Edit, Words, apply};
use serde_json::Value;

fn thresholds(v: &Value) -> Thresholds {
    let g = |k: &str| v.get(k).and_then(Value::as_f64);
    Thresholds {
        case: g("case"),
        punct: g("punct"),
        slip_nonword: g("slip_nonword"),
        slip_word: g("slip_word"),
        word_ins: g("word_ins"),
        word_del: g("word_del"),
        other: g("other"),
    }
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_rust_gate_gives_the_pythons_edits_and_shown_sentences_on_every_recorded_answer() {
    check(&serde_json::from_str(include_str!("data/correct_golden.json")).unwrap(), 400);
}

/// The same on a bigger file of the same kind (`GRAYLING_CORRECT_GOLDEN=file`, made by tools/golden/correct_make.py with a bigger list of sets).
#[test]
#[ignore = "needs GRAYLING_CORRECT_GOLDEN"]
fn the_same_on_a_bigger_file() {
    let path = std::env::var("GRAYLING_CORRECT_GOLDEN").expect("GRAYLING_CORRECT_GOLDEN");
    check(&serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap(), 1000);
}

fn check(golden: &Value, least: usize) {
    let settings: Vec<(String, Thresholds)> = golden["gate"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), thresholds(v))).collect();
    assert_eq!(settings.len(), 4);
    let records = golden["records"].as_array().unwrap();
    assert!(records.len() >= least);
    let (mut with_edits, mut shown_5) = (0, 0);
    for (n, r) in records.iter().enumerate() {
        let text = r["text"].as_str().unwrap();
        let out = r["out"].as_str().unwrap().trim();
        let lp: Vec<Tok> =
            r["lp"].as_array().unwrap().iter().map(|t| Tok { text: t[0].as_str().unwrap().into(), lp: t[1].as_f64().unwrap() }).collect();
        // The words the Python knew of the sentence (the word list itself is tested on its own).
        let words = Words::from_words(r["known"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()));
        let at = format!("record {n} ({}): {text:?} -> {out:?}", r["set"].as_str().unwrap());
        let guard_ok = gate::fix_guard(text, out) && out != text;
        assert_eq!(guard_ok, r["guard_ok"].as_bool().unwrap(), "the guard, {at}");
        let want = r["edits"].as_array().unwrap();
        let got = if guard_ok { gate::edits(text, out, &lp, &words) } else { Vec::new() };
        assert_eq!(got.len(), want.len(), "the number of edits, {at}");
        for (g, w) in got.iter().zip(want) {
            assert_eq!(g.kind, w["kind"].as_str().unwrap(), "kind, {at}");
            match w["conf"].as_f64() {
                Some(c) => assert!((g.conf.unwrap() - c).abs() < 1e-9, "confidence {:?} against {c}, {at}", g.conf),
                None => assert!(g.conf.is_none(), "{at}"),
            }
            assert_eq!((g.i1, g.i2), (w["i1"].as_u64().unwrap() as usize, w["i2"].as_u64().unwrap() as usize), "span, {at}");
            let new: Vec<&str> = w["new"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
            assert_eq!(g.new.iter().map(String::as_str).collect::<Vec<_>>(), new, "words, {at}");
        }
        with_edits += usize::from(!want.is_empty());
        for (name, t) in &settings {
            let shown = gate::gated(text, out, &lp, t, &words);
            let edits: Vec<Edit> = shown
                .iter()
                .map(|s| Edit { start: s.start, end: s.end, replacement: s.replacement.clone(), kind: s.kind.into() })
                .collect();
            let got = apply(text, &edits);
            let want = r["final"][name].as_str().unwrap();
            // (The Python joins the words with single spaces; the Rust edits leave the whitespace of the sentence between the words it keeps.)
            let same = if edits.is_empty() { want == text } else { norm(&got) == want };
            assert!(same, "the sentence shown at {name}: {got:?} against {want:?}, {at}");
            // edits are in order, inside the sentence, and do not overlap
            let n = text.chars().count();
            let mut prev = 0;
            for e in &edits {
                assert!(prev <= e.start && e.start <= e.end && e.end <= n, "an edit out of place, {at}");
                prev = e.end;
            }
            if name == "5%" && !edits.is_empty() {
                shown_5 += 1;
            }
        }
    }
    assert!(with_edits > 200 && shown_5 > 100, "the file exercises the gate: {with_edits} sentences with edits, {shown_5} shown at 5%");
}

/// A language model that answers with a recorded completion.
struct Recorded(Option<grayling::correct::Completion>, std::sync::Arc<std::sync::Mutex<Vec<(String, u32)>>>);

impl grayling::llm::LargeModel for Recorded {
    fn top_logprobs(&mut self, _: &[u32]) -> grayling::Result<Vec<(u32, f32)>> {
        Err(grayling::Error::Llm("not for suggestions".into()))
    }
    fn complete(&mut self, prompt: &str, n: u32, stop: Option<&dyn Fn() -> bool>) -> grayling::Result<grayling::correct::Completion> {
        self.1.lock().unwrap().push((prompt.to_string(), n));
        if stop.is_some_and(|f| f()) {
            return Err(grayling::Error::Cancelled);
        }
        self.0.clone().ok_or_else(|| grayling::Error::LlmUnavailable("gone".into()))
    }
}

#[test]
fn the_engine_asks_with_the_research_prompt_and_gives_the_shown_edits_in_characters() {
    use grayling::correct::{Completion, CorrectRequest, Corrector, GateFile, Mode};
    let golden: Value = serde_json::from_str(include_str!("data/correct_golden.json")).unwrap();
    let gate = serde_json::json!({"settings": {"5%": {"thresholds": golden["gate"]["5%"]}}}).to_string();
    // a sentence of real typing that the 5 % gate fixes
    let r = golden["records"].as_array().unwrap().iter().find(|r| r["set"] == "typed" && r["final"]["5%"] != r["text"]).unwrap();
    let text = r["text"].as_str().unwrap();
    let done = Completion {
        content: format!(" {}", r["out"].as_str().unwrap()),
        tokens: r["lp"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| Tok { text: t[0].as_str().unwrap().into(), lp: t[1].as_f64().unwrap() })
            .collect(),
    };
    let words = Words::from_words(r["known"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()));
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut e = grayling::Engine::new();
    let ask = |e: &mut grayling::Engine, mode, lang: Option<&str>| {
        e.correct(&CorrectRequest { text: text.into(), mode, lang: lang.map(Into::into), ..Default::default() }, None)
    };
    // nothing loaded: unavailable, not a panic
    assert!(matches!(ask(&mut e, Mode::Fix, None), Err(grayling::Error::LlmUnavailable(_))));
    e.set_corrector(Some(Corrector::new(GateFile::parse(&gate).unwrap(), words)));
    e.set_llm(Some(Box::new(Recorded(Some(done), seen.clone()))));
    let c = ask(&mut e, Mode::Fix, Some("en-US")).unwrap();
    assert_eq!(norm(&c.text), r["final"]["5%"].as_str().unwrap());
    assert!(!c.edits.is_empty() && c.edits.iter().all(|x| x.start <= x.end));
    let (prompt, n) = seen.lock().unwrap()[0].clone();
    assert!(prompt.starts_with("Each text below is followed by its corrected version. The correction fixes spelling"));
    assert!(prompt.ends_with(&format!("Text: {text}\nCorrected:")));
    assert_eq!(n as usize, text.chars().count() + 24);
    // a language the adapter was not trained on: nothing is asked
    let asked = seen.lock().unwrap().len();
    let c = ask(&mut e, Mode::Fix, Some("ja")).unwrap();
    assert!(c.edits.is_empty() && c.text == text);
    assert_eq!(seen.lock().unwrap().len(), asked);
    // too long
    let long = CorrectRequest { text: "x".repeat(401), ..Default::default() };
    assert!(matches!(e.correct(&long, None), Err(grayling::Error::Request(_))));
    // cancelled
    assert!(matches!(
        e.correct(&CorrectRequest { text: text.into(), ..Default::default() }, Some(&|| true)),
        Err(grayling::Error::Cancelled)
    ));
}

/// The whole path against a real llama-server that has the adapter in it (`GRAYLING_LIVE_URL=http://127.0.0.1:PORT`, started with
/// `--lora ADAPTER --lora-init-without-apply -np 2`) and the release's folder (`GRAYLING_LIVE_DIR`: `gate.json`, `vocab.bin`): the sentence
/// the engine gives for the recorded sentences must be the one the research's run gave (the model's answers are greedy, so only the
/// numerics of another build can differ). `GRAYLING_LIVE_N` sentences (every k-th of the file, default 100).
#[test]
#[ignore = "needs a llama-server with the adapter: GRAYLING_LIVE_URL and GRAYLING_LIVE_DIR"]
fn the_engine_against_a_real_server_gives_the_research_sentences() {
    use grayling::correct::{CorrectRequest, Corrector, GateFile, Mode};
    let url = std::env::var("GRAYLING_LIVE_URL").expect("GRAYLING_LIVE_URL");
    let dir = std::path::PathBuf::from(std::env::var("GRAYLING_LIVE_DIR").expect("GRAYLING_LIVE_DIR"));
    let n: usize = std::env::var("GRAYLING_LIVE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(100);
    let golden: Value = serde_json::from_str(include_str!("data/correct_golden.json")).unwrap();
    let gate = GateFile::parse(&std::fs::read_to_string(dir.join("gate.json")).unwrap()).unwrap();
    let words = Words::from_bytes(std::fs::read(dir.join("vocab.bin")).unwrap()).unwrap();
    let mut e = grayling::Engine::new();
    e.set_corrector(Some(Corrector::new(gate, words)));
    e.set_llm(Some(Box::new(grayling::llm::LlamaClient::new(&url, 1000, std::time::Duration::from_secs(2)).unwrap().with_adapter(true))));
    let records = golden["records"].as_array().unwrap();
    let step = (records.len() / n).max(1);
    let (mut same, mut total, mut changed_same, mut changed) = (0, 0, 0, 0);
    let mut ms = Vec::new();
    for r in records.iter().step_by(step) {
        let text = r["text"].as_str().unwrap();
        let want = r["final"]["5%"].as_str().unwrap();
        let t = std::time::Instant::now();
        // (A computer busy with other work can make the server miss the engine's time limit: that one is asked again.)
        let c = (0..4)
            .find_map(|_| e.correct(&CorrectRequest { text: text.into(), mode: Mode::Fix, ..Default::default() }, None).ok())
            .expect("the server answered");
        ms.push(t.elapsed().as_secs_f64() * 1000.0);
        total += 1;
        let ok = norm(&c.text) == norm(want);
        same += ok as usize;
        if want != text {
            changed += 1;
            changed_same += ok as usize;
        }
        if !ok {
            eprintln!("DIFFERENT ({}): {text:?}\n  engine {:?}\n  research {want:?}", r["set"], c.text);
        }
    }
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    eprintln!(
        "{same}/{total} the same ({changed_same}/{changed} where the research changed something); median {:.0} ms, p90 {:.0} ms, max {:.0} ms",
        ms[ms.len() / 2],
        ms[ms.len() * 9 / 10],
        ms[ms.len() - 1]
    );
    assert!(same * 100 >= total * 95, "the engine and the research agree on at least 95 %");
}

/// Suggestions with the adapter loaded and not applied (every request saying scale 0, the suggestions' slot) against a server without it: the
/// same words, decisions and confidences (`GRAYLING_PLAIN_URL`, `GRAYLING_LIVE_URL` (with the adapter), `GRAYLING_REAL` (the folder of real.json),
/// `GRAYLING_MODEL` (a release folder); `GRAYLING_LIVE_N` requests of its 991).
#[test]
#[ignore = "needs two llama-servers, one with the adapter"]
fn suggestions_with_the_adapter_loaded_at_scale_zero_are_the_base_models() {
    use grayling::api::{Calibration, LoadOptions, Request, WordConf};
    use grayling::llm::LlamaClient;
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k}"));
    let g: Value =
        serde_json::from_str(&std::fs::read_to_string(std::path::Path::new(&env("GRAYLING_REAL")).join("real.json")).unwrap()).unwrap();
    let requests: Vec<Request> = g["requests"].as_array().unwrap().iter().map(|r| serde_json::from_value(r.clone()).unwrap()).collect();
    let marg: Calibration = serde_json::from_value(g["calibration_marg"].clone()).unwrap();
    let n: usize = std::env::var("GRAYLING_LIVE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(100);
    let options = LoadOptions { threads: 2, fix: true, word_conf: WordConf::Marg, ..LoadOptions::default() };
    let make = |url: String, adapter: bool| {
        let mut e = grayling::Engine::new();
        let llm = LlamaClient::new(&url, options.k, std::time::Duration::from_secs(30)).unwrap().with_adapter(adapter);
        e.load(std::path::Path::new(&env("GRAYLING_MODEL")), None, Some(Box::new(llm)), &options, None, Some(&marg)).unwrap();
        e
    };
    let (mut plain, mut with) = (make(env("GRAYLING_PLAIN_URL"), false), make(env("GRAYLING_LIVE_URL"), true));
    let (mut total, mut same_words, mut same_all, mut llm_used) = (0, 0, 0, 0);
    let mut worst: f64 = 0.0;
    for r in requests.iter().step_by((requests.len() / n).max(1)) {
        let (a, b) = (plain.suggest(r, None).unwrap(), with.suggest(r, None).unwrap());
        total += 1;
        llm_used += (a.plan.name() != "slm") as usize;
        let w = a.word == b.word && a.next == b.next && a.show == b.show && a.show_next == b.show_next;
        let c = (a.conf - b.conf).abs().max((a.conf_next - b.conf_next).abs());
        worst = worst.max(c);
        same_words += w as usize;
        let ok = w && c <= 5e-3;
        same_all += ok as usize;
        if !ok {
            eprintln!(
                "DIFFERENT {:?}: plain {:?}/{:?} {:.4} show {}, adapter {:?}/{:?} {:.4} show {}",
                r.text, a.word, a.next, a.conf, a.show, b.word, b.next, b.conf, b.show
            );
        }
    }
    eprintln!(
        "{same_all}/{total} the same (words and decisions {same_words}; {llm_used} planned with the language model); the largest difference in a confidence {worst:.5}"
    );
    assert_eq!(same_all, total);
}
