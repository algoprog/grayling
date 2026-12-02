//! The engine's tests, ported from the Python engine's (`tests/test_engine.py`, `test_worker.py`): they run on the tiny release of
//! `tests/golden/tiny` (the Python tests' own is made on the fly; this is the same kind of thing: random weights, a small vocabulary).
//! A language model is a [`Fake`]; the check of a word typed wrong is replaced by a stand-in where a test is about what the engine gives it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::*;

fn golden() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn release() -> PathBuf {
    golden().join("tiny")
}

fn opts() -> LoadOptions {
    LoadOptions { threads: 1, ..LoadOptions::default() }
}

fn req(surface: Surface, text: &str) -> Request {
    Request { surface, text: text.into(), ..Request::default() }
}

fn chat(text: &str) -> Request {
    req(Surface::Chat, text)
}

fn text(text: &str) -> Request {
    req(Surface::Text, text)
}

fn tok() -> Tokenizer {
    Tokenizer::from_file(release().join("tokenizer.json")).unwrap()
}

fn ids_of(t: &Tokenizer, s: &str) -> Vec<u32> {
    t.encode(s, false).unwrap().get_ids().to_vec()
}

const V: usize = 424;

// ---- a language model that is a script ------------------------------------------------------------------------------------------------

type Script = Box<dyn Fn(&[u32]) -> Vec<(u32, f32)> + Send>;

#[derive(Clone, Copy, PartialEq)]
enum Failure {
    /// The server is not there.
    Unavailable,
    /// The server answers without probabilities.
    NoAnswer,
}

struct FakeState {
    script: Script,
    requests: Vec<Vec<u32>>,
    failure: Option<Failure>,
}

/// A stand-in for llama-server: the top list a script gives for the prompt, every prompt asked for kept.
#[derive(Clone)]
struct Fake(Arc<Mutex<FakeState>>);

impl Fake {
    fn new() -> Fake {
        Fake::with(Box::new(default_script))
    }

    fn with(script: Script) -> Fake {
        Fake(Arc::new(Mutex::new(FakeState { script, requests: Vec::new(), failure: None })))
    }

    fn boxed(&self) -> Option<Box<dyn LargeModel>> {
        Some(Box::new(self.clone()))
    }

    fn requests(&self) -> Vec<Vec<u32>> {
        self.0.lock().unwrap().requests.clone()
    }

    fn count(&self) -> usize {
        self.0.lock().unwrap().requests.len()
    }

    fn fail(&self, f: Option<Failure>) {
        self.0.lock().unwrap().failure = f;
    }

    fn script(&self, s: Script) {
        self.0.lock().unwrap().script = s;
    }
}

impl LargeModel for Fake {
    fn top_logprobs(&mut self, prompt: &[u32]) -> Result<Vec<(u32, f32)>> {
        std::thread::sleep(std::time::Duration::from_micros(300)); // a server takes a moment (milliseconds are measured to a tenth)
        let mut st = self.0.lock().unwrap();
        st.requests.push(prompt.to_vec());
        match st.failure {
            Some(Failure::Unavailable) => Err(Error::LlmUnavailable("llama-server is not reachable".into())),
            Some(Failure::NoAnswer) => Err(Error::Llm("llama-server answered with no probabilities".into())),
            None => Ok((st.script)(prompt)),
        }
    }
}

/// A made-up peaked distribution that depends on the prompt's last token (the Python fake's idea).
fn default_script(prompt: &[u32]) -> Vec<(u32, f32)> {
    let mut x = (*prompt.last().unwrap_or(&0) as u64 % 1000 + 1) * 2654435761;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let mut ids: Vec<u32> = Vec::new();
    while ids.len() < 50 {
        let i = (next() % V as u64) as u32;
        if !ids.contains(&i) {
            ids.push(i);
        }
    }
    let mut p: Vec<f64> = (0..50).map(|_| ((next() % 4000) as f64 / 1000.0 - 2.0).exp()).collect();
    let s: f64 = p.iter().sum();
    p.iter_mut().for_each(|x| *x *= 0.97 / s);
    let mut top: Vec<(u32, f32)> = ids.into_iter().zip(p).map(|(i, p)| (i, p.ln() as f32)).collect();
    top.sort_by(|a, b| b.1.total_cmp(&a.1));
    top
}

/// A language model that spells `spell` (token by token) after the prompt's first `base_len` tokens.
fn llm_script(t: &Tokenizer, spell: &str, base_len: usize) -> Script {
    let ids = ids_of(t, spell);
    Box::new(move |prompt: &[u32]| {
        let i = prompt.len() as i64 - base_len as i64;
        if i >= 0 && (i as usize) < ids.len() {
            let mut top = vec![(ids[i as usize], 0.9f32.ln())];
            top.extend((0..V as u32).filter(|&j| j != ids[i as usize]).take(60).map(|j| (j, (0.1f32 / 60.0).ln())));
            return top;
        }
        (0..60).map(|j| (j, (1.0f32 / 60.0).ln())).collect()
    })
}

fn engine_with(llm: &Fake, o: LoadOptions) -> Engine {
    let mut e = Engine::new();
    e.load(&release(), None, llm.boxed(), &o, None, None).unwrap();
    e
}

fn engine() -> Engine {
    let mut e = Engine::new();
    e.load(&release(), None, None, &opts(), None, None).unwrap();
    e
}

fn engine_opts(o: LoadOptions) -> Engine {
    let mut e = Engine::new();
    e.load(&release(), None, None, &o, None, None).unwrap();
    e
}

fn suggest(e: &mut Engine, r: &Request) -> Answer {
    e.suggest(r, None).unwrap()
}

/// The language model's answers the engine kept for the next request are forgotten (a test that counts what the model is asked).
fn forget(e: &mut Engine) {
    e.tops.clear();
}

fn prep(e: &mut Engine, r: &Request) -> Prepared {
    let rel = e.rel.clone().unwrap();
    prepare(&rel, &e.opts, &mut e.enc, r, &r.text).unwrap()
}

// ---- a personal model beside the release ----------------------------------------------------------------------------------------------

/// A folder with a personal model (the golden one's weights) that wrote in these languages.
fn personal(languages: &[(&str, u64)]) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    for f in ["config.json", "model.safetensors"] {
        std::fs::copy(golden().join("personal").join(f), d.path().join(f)).unwrap();
    }
    let langs: BTreeMap<&str, u64> = languages.iter().copied().collect();
    std::fs::write(d.path().join("meta.json"), serde_json::json!({"trained_at": 1, "tokens": 5000, "languages": langs}).to_string())
        .unwrap();
    d
}

fn personal_engine(pd: &Path, llm: &Fake, o: LoadOptions) -> Engine {
    let mut e = Engine::new();
    e.load(&release(), Some(pd), llm.boxed(), &o, None, None).unwrap();
    e
}

const EN: &str = "the quick brown fox jumps over the lazy dog and we are writing a message";
const EL: &str = "ευχαριστώ πολύ για τη βοήθεια σας καλημέρα σας τι κάνετε σήμερα";

// ---- thresholds -----------------------------------------------------------------------------------------------------------------------

fn cal(v: serde_json::Value) -> Calibration {
    serde_json::from_value(v).unwrap()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-7
}

#[test]
fn theta_interpolates_and_clamps() {
    let c = cal(serde_json::json!({"mix": {"0.3": 0.2, "0.4": 0.3, "0.5": 0.5}, "llm": {"0.4": 0.35}}));
    assert!(near(theta_for(&c, "mix", 0.35), 0.25));
    assert!(near(theta_for(&c, "mix", 0.45), 0.4));
    assert!(near(theta_for(&c, "mix", 0.3), 0.2));
    assert!(near(theta_for(&c, "mix", 0.1), 0.2));
    assert!(near(theta_for(&c, "mix", 0.6), 0.5));
    assert!(near(theta_for(&c, "llm", 0.5), 0.35));
    assert!(near(theta_for(&c, "slm", 0.4), 0.3), "no table of its own: the mix's");
    assert!(near(theta_for(&Calibration::new(), "slm", 0.4), 0.4));
}

#[test]
fn with_points_adds_thresholds_the_release_does_not_list() {
    let c = cal(serde_json::json!({"mix": {"0.3": 0.2, "0.4": 0.3, "0.5": 0.5}, "llm": {"0.3": 0.25, "0.4": 0.35}}));
    let before = c.clone();
    let extra = cal(serde_json::json!({"mix": {"0.2": 0.08, "0.25": 0.14}, "llm": {"0.2": 0.1}, "slm": {"0.2": 0.11}}));
    let out = with_points(&c, Some(&extra));
    assert_eq!(out["mix"], cal(serde_json::json!({"m": {"0.3": 0.2, "0.4": 0.3, "0.5": 0.5, "0.2": 0.08, "0.25": 0.14}}))["m"]);
    assert_eq!(out["llm"], cal(serde_json::json!({"m": {"0.3": 0.25, "0.4": 0.35, "0.2": 0.1}}))["m"]);
    assert!(!out.contains_key("slm"), "the release has no table for it: it keeps using the mix's");
    assert_eq!(c, before, "the input is not changed");
    // a precision the release lists is never replaced, however it is written
    let out = with_points(
        &cal(serde_json::json!({"mix": {"0.30": 0.2, "0.4": 0.3}})),
        Some(&cal(serde_json::json!({"mix": {"0.3": 0.99, "0.4": 0.99, "0.2": 0.05}}))),
    );
    assert_eq!(out["mix"], cal(serde_json::json!({"m": {"0.30": 0.2, "0.4": 0.3, "0.2": 0.05}}))["m"]);
    let out = with_points(&cal(serde_json::json!({"mix": {"0.3": 0.2}})), Some(&cal(serde_json::json!({"mix": {"0.30": 0.99}}))));
    assert_eq!(out["mix"], cal(serde_json::json!({"m": {"0.3": 0.2}}))["m"]);
    // nothing to add, or nothing to add to
    assert_eq!(with_points(&c, None), c);
    assert_eq!(with_points(&c, Some(&Calibration::new())), c);
    assert!(with_points(&Calibration::new(), Some(&extra)).is_empty());
    // the merged table interpolates between the new point and the release's first
    let m = with_points(&c, Some(&extra));
    assert!(near(theta_for(&c, "mix", 0.2), 0.2), "as the release alone: clamped to the 0.3 threshold");
    for (plan, p, want) in [
        ("mix", 0.2, 0.08),
        ("mix", 0.25, 0.14),
        ("mix", 0.275, 0.17),
        ("mix", 0.3, 0.2),
        ("mix", 0.35, 0.25),
        ("mix", 0.1, 0.08),
        ("llm", 0.2, 0.1),
        ("llm", 0.25, 0.175),
        ("slm", 0.2, 0.08),
    ] {
        assert!((theta_for(&m, plan, p) - want).abs() < 1e-9, "{plan} {p}: {} against {want}", theta_for(&m, plan, p));
    }
}

// ---- the small model alone ------------------------------------------------------------------------------------------------------------

#[test]
fn small_model_alone_answers_in_the_documented_shape() {
    let mut e = engine();
    let r = Request {
        reply: Some("Hello, how can I help you today?".into()),
        precision: Some(0.4),
        ..chat("we are writing a message to the as")
    };
    let out = suggest(&mut e, &r);
    assert_eq!(out.plan, Plan::Slm);
    assert!(near(out.theta, 0.15));
    assert_eq!(out.show, out.conf >= 0.15);
    assert_eq!(out.ms.llm, 0.0);
    assert!((0.0..=1.0).contains(&out.conf));
    assert_eq!(out.model.as_deref(), Some("base"));
    assert!(out.rows >= 1);
    let json = serde_json::to_value(&out).unwrap();
    for k in ["word", "next", "conf", "conf_next", "theta", "show", "show_next", "plan", "rows", "ms", "model"] {
        assert!(json.get(k).is_some(), "{k}");
    }
    assert!(json["ms"].get("total").is_some() && json["ms"].get("llm").is_some() && json["ms"].get("slm").is_some());
}

#[test]
fn typed_letters_are_not_repeated_in_the_word() {
    let mut e = engine();
    let out = suggest(&mut e, &text("the quick brown fo"));
    assert!(!(out.word.starts_with("fo") && out.word.chars().count() > 8));
    assert_eq!(out.word, out.word.trim_end());
}

#[test]
fn typed_words_and_context_words_limit_what_is_read() {
    let mut e = engine();
    let t = format!("{} wor", (0..30).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" "));
    let reply = (0..30).map(|i| format!("r{i}")).collect::<Vec<_>>().join(" ");
    let base = Request { reply: Some(reply.clone()), ..chat(&t) };
    let full = prep(&mut e, &base);
    let few = prep(&mut e, &Request { typed_words: Some(5), context_words: Some(3), ..base.clone() });
    let none = prep(&mut e, &Request { context_words: Some(0), ..base.clone() });
    assert_eq!(few.target_text, "w25 w26 w27 w28 w29");
    assert_eq!(few.ctx_text, "r27 r28 r29");
    assert_eq!(full.target_text.split(' ').next(), Some("w0"));
    assert_eq!(none.ctx_text, "");
    assert_eq!(&none.slm_ids[..2], &[vocab::BOS, vocab::USER]);
    assert!(few.llm_prompt.len() < full.llm_prompt.len());
    let doc = prep(&mut e, &Request { doc: Some(reply), context_words: Some(2), ..req(Surface::Doc, "a b c") });
    assert_eq!(doc.ctx_text, "r28 r29");
    e.opts.typed_words = 7; // the load options are the default
    assert_eq!(prep(&mut e, &chat(&t)).target_text.matches(' ').count(), 6);
    let r = Request { reply: Some("x".into()), typed_words: Some(5), context_words: Some(0), ..chat(&t) };
    assert_eq!(suggest(&mut e, &r).plan, Plan::Slm);
    // 0 is zero, not the default
    let zero = prep(&mut e, &Request { typed_words: Some(0), ..chat("one two three wor") });
    assert_eq!(zero.target_text, "");
    assert_eq!(prep(&mut e, &chat("one two three wor")).target_text, "one two three");
}

#[test]
fn a_reply_is_read_on_every_surface_in_the_chat_form_the_trainer_learns_it_in() {
    let mut e = engine();
    let reply = (0..130).map(|i| format!("r{i}")).collect::<Vec<_>>().join(" ");
    let typed = "one two three wor";
    let chat_req = Request { reply: Some(reply.clone()), ..chat(typed) };
    let want = prep(&mut e, &chat_req);
    assert_eq!(&want.slm_ids[..2], &[vocab::BOS, vocab::AGENT]);
    assert!(want.slm_ids.contains(&vocab::USER) && !want.slm_ids.contains(&vocab::DOC));
    // 100 words, the load options' number, and the last ones
    assert_eq!(want.ctx_text.split(' ').count(), 100);
    assert!(want.ctx_text.starts_with("r30 ") && want.ctx_text.ends_with("r129"));
    // a text and a document without one of its own read it just the same: the same ids for both models
    for surface in [Surface::Text, Surface::Doc] {
        let got = prep(&mut e, &Request { reply: Some(reply.clone()), ..req(surface, typed) });
        assert_eq!(got.slm_ids, want.slm_ids, "{surface:?}: the small model's ids");
        assert_eq!(got.llm_prompt, want.llm_prompt, "{surface:?}: the language model's prompt");
        assert_eq!(got.ctx_text, want.ctx_text, "{surface:?}");
    }
    // `context_words` cuts it on each of them
    for surface in [Surface::Chat, Surface::Text, Surface::Doc] {
        let few = prep(&mut e, &Request { reply: Some(reply.clone()), context_words: Some(3), ..req(surface, typed) });
        assert_eq!(few.ctx_text, "r127 r128 r129", "{surface:?}");
        let none = prep(&mut e, &Request { reply: Some(reply.clone()), context_words: Some(0), ..req(surface, typed) });
        assert_eq!(none.ctx_text, "", "{surface:?}");
    }
    // no reply: the prefixes of before
    assert_eq!(&prep(&mut e, &text(typed)).slm_ids[..2], &[vocab::BOS, vocab::DOC]);
    assert_eq!(&prep(&mut e, &req(Surface::Doc, typed)).slm_ids[..2], &[vocab::BOS, vocab::DOC]);
    assert_eq!(&prep(&mut e, &chat(typed)).slm_ids[..2], &[vocab::BOS, vocab::USER]);
    // a document that is given is read, and the reply is not (as before)
    let with_doc = prep(&mut e, &Request { doc: Some("the document so far".into()), reply: Some(reply), ..req(Surface::Doc, typed) });
    assert_eq!(with_doc.ctx_text, "the document so far");
    assert_eq!(&with_doc.slm_ids[..2], &[vocab::BOS, vocab::DOC]);
    // a text that answers something is suggested for, and the answer is the chat's when the plan is the same
    let t = Request { reply: Some("Hello, how can I help you today?".into()), ..text("we are writing a message to the as") };
    let c = Request { surface: Surface::Chat, cache: Some(false), ..t.clone() };
    let (a_text, a_chat) = (suggest(&mut e, &t), suggest(&mut e, &c));
    assert_eq!((a_text.word, a_text.next), (a_chat.word, a_chat.next));
}

#[test]
fn empty_and_overlong_typed_words() {
    let mut e = engine();
    let out = suggest(&mut e, &text(""));
    assert!(out.word.is_empty() || !out.word.is_empty()); // an answer (any)
    let out = suggest(&mut e, &text(&"x".repeat(500)));
    assert_eq!((out.word.as_str(), out.show), ("", false));
    assert_eq!((out.theta, out.plan, out.rows), (1.0, Plan::Slm, 0));
}

#[test]
fn state_of_the_small_model_is_extended_not_run_again() {
    let mut e = engine();
    let base =
        Request { reply: Some("Hello, how can I help you today?".into()), next: Some(false), ..chat("we are writing a message to the as") };
    suggest(&mut e, &base);
    let full = e.base.as_ref().unwrap().runner.fed;
    suggest(&mut e, &Request { text: "we are writing a message to the ass".into(), ..base.clone() }); // one more letter typed
    let steps_only = e.base.as_ref().unwrap().runner.fed - full;
    assert!(steps_only <= 8, "{steps_only}");
    let before = e.base.as_ref().unwrap().runner.fed;
    suggest(&mut e, &Request { text: "we are writing a message to the assistant is".into(), ..base.clone() }); // grew by a few tokens
    let grown = e.base.as_ref().unwrap().runner.fed - before;
    assert!(grown < full / 2, "{grown} against {full}");
    // and the extended state equals a state run from scratch
    let ids = e.base.as_ref().unwrap().runner.ids.clone();
    let row = e.base.as_ref().unwrap().runner.base_row().unwrap().clone();
    let mut fresh = SlmRunner::new(e.base.as_ref().unwrap().model.clone());
    fresh.prepare(&ids).unwrap();
    let want = fresh.base_row().unwrap();
    let worst = row.iter().zip(want.iter()).filter(|(a, b)| a.is_finite() && b.is_finite()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(worst < 1e-4, "{worst}");
    assert!(row.iter().zip(want.iter()).all(|(a, b)| a.is_finite() == b.is_finite()));
    // a context that is not an extension starts again
    suggest(&mut e, &Request { text: "hello world how are you today a".into(), ..base });
    assert!(e.base.as_ref().unwrap().runner.fed - before - grown > 5);
}

#[test]
fn cancel_stops_decoding_between_steps() {
    let mut e = engine();
    let n = std::cell::Cell::new(0);
    let cancelled = || {
        n.set(n.get() + 1);
        n.get() > 1
    };
    let r = e.suggest(&text("the quick br"), Some(&cancelled));
    assert!(matches!(r, Err(Error::Cancelled)));
    assert!(e.suggest(&text("the quick br"), None).is_ok(), "the engine is as it was");
}

#[test]
fn statistics() {
    let mut e = engine();
    assert_eq!((e.requests(), e.percentile(0.5)), (0, None));
    for i in 0..5 {
        suggest(&mut e, &text(&format!("the quick br{}", "o".repeat(i))));
    }
    assert_eq!(e.requests(), 5);
    assert!(e.percentile(0.5).unwrap() <= e.percentile(0.9).unwrap());
    for _ in 0..520 {
        e.record(1.0);
    }
    assert_eq!(e.durations.len(), 500);
}

#[test]
fn a_suggest_without_a_release_is_an_error() {
    let mut e = Engine::new();
    assert!(!e.is_loaded());
    assert!(e.suggest(&text("hello"), None).is_err());
}

// ---- the language model ---------------------------------------------------------------------------------------------------------------

#[test]
fn doc_uses_the_language_model_and_reads_its_prompt() {
    let t = tok();
    let fake = Fake::new();
    let mut e = engine_with(&fake, opts());
    let doc = "The project is about writing a small parser. ".repeat(3);
    let ctx = vocab::last_words(&doc, 100).to_string();
    let mut want = ids_of(&t, &format!("{ctx}\n\n"));
    want.extend(ids_of(&t, "the quick"));
    fake.script(llm_script(&t, " brown fox today", want.len()));
    let r = Request { doc: Some(doc), next: Some(true), precision: Some(0.4), ..req(Surface::Doc, "the quick bro") };
    let out = suggest(&mut e, &r);
    assert_eq!(out.plan, Plan::Llm);
    assert_eq!(out.word, "wn");
    assert_eq!(out.next, " fox");
    assert!(out.conf > 0.5);
    assert!(out.show);
    assert!(near(out.theta, 0.35));
    assert_eq!(fake.requests()[0], want);
    assert!(out.ms.llm > 0.0);
    assert_eq!(out.model, None, "the language model alone uses no small model");
}

#[test]
fn a_lone_space_is_not_taken_for_the_word() {
    let t = tok();
    let fake = Fake::new();
    let mut e = engine_with(&fake, opts());
    let base = ids_of(&t, "\n\n").len() + ids_of(&t, "is it the").len();
    let space = t.token_to_id("\u{120}").unwrap();
    let spell = llm_script(&t, " project plan", base);
    fake.script(Box::new(move |prompt| {
        let top = spell(prompt);
        if prompt.len() == base {
            let mut v = vec![(space, 0.6f32.ln())];
            v.extend(top.into_iter().filter(|(i, _)| *i != space));
            v
        } else {
            top
        }
    }));
    let out = suggest(&mut e, &Request { next: Some(true), ..req(Surface::Doc, "is it the ") });
    assert_eq!((out.word.as_str(), out.next.as_str()), ("project", " plan"));
    assert!(out.conf > 0.7, "not 0.6 / 0.9 of a path through the lone space: {}", out.conf);
    let out = suggest(&mut e, &Request { next: Some(false), ..req(Surface::Doc, "is it the proj") });
    assert_eq!(out.word, "ect");
    assert!(out.conf > 0.7);
}

#[test]
fn without_next_the_next_word_is_not_decoded() {
    let t = tok();
    let fake = Fake::new();
    let mut e = engine_with(&fake, opts());
    let base = ids_of(&t, "\n\n").len() + ids_of(&t, "the quick").len();
    fake.script(llm_script(&t, " brown fox today", base));
    let a = suggest(&mut e, &Request { next: Some(false), switch: Some(false), ..text("the quick bro") });
    assert_eq!(a.next, "");
    let n_without = fake.count();
    forget(&mut e);
    suggest(&mut e, &Request { next: Some(true), switch: Some(false), ..text("the quick bro") });
    assert!(fake.count() - n_without > n_without);
}

#[test]
fn a_low_confidence_word_skips_the_next_word() {
    let fake = Fake::with(Box::new(|_| (0..60).map(|j| (j, (1.0f32 / 60.0).ln())).collect()));
    let mut e = engine_with(&fake, opts());
    let out = suggest(&mut e, &Request { next: Some(true), ..req(Surface::Doc, "the quick bro") });
    assert!(!out.show);
    assert_eq!((out.next.as_str(), out.conf_next, out.show_next), ("", 0.0, false));
}

#[test]
fn plan_follows_the_language_guess() {
    let fake = Fake::new();
    let mut e = engine_with(&fake, opts());
    let c = |t: &str| Request { reply: Some(String::new()), ..chat(t) };
    let out = suggest(&mut e, &c(&format!("{EN} th")));
    assert_eq!((out.plan, out.lang.as_deref()), (Plan::Llm, Some("eng_Latn")), "the switch gives English to the language model");
    let out = suggest(&mut e, &c(&format!("{EL} κα")));
    assert_eq!((out.plan, out.lang.as_deref()), (Plan::Mix, Some("ell_Grek")));
    let out = suggest(&mut e, &Request { switch: Some(false), ..c(&format!("{EN} th")) });
    assert_eq!(out.plan, Plan::Mix);
    let out = suggest(&mut e, &c("the quick brown fox = foo(bar[0]) + /usr/bin/the_lazy_dog_x.sh th"));
    assert_eq!((out.plan, out.lang), (Plan::Mix, None), "code is not a language");
    let out = suggest(&mut e, &c("the qu"));
    assert_eq!((out.plan, out.lang), (Plan::Mix, None), "too few tokens to guess a language");
}

#[test]
fn mix_asks_the_language_model_for_each_step_and_mixes() {
    let fake = Fake::new();
    let mut e = engine_with(&fake, LoadOptions { word_conf: WordConf::Greedy, ..opts() }); // (the other spellings of a word ask for sibling prompts)
    let out = suggest(&mut e, &Request { switch: Some(false), ..text("we write a mess") });
    assert_eq!(out.plan, Plan::Mix);
    assert!(fake.count() >= 1);
    assert!(out.ms.llm > 0.0 && out.ms.slm > 0.0);
    // each step's prompt extends the one before by the decoded token
    let prompts = fake.requests();
    assert!(prompts.windows(2).all(|w| w[1].len() == w[0].len() + 1 && w[1][..w[0].len()] == w[0][..]));
}

#[test]
fn a_language_model_that_stops_answering_falls_back_to_the_small_model() {
    let fake = Fake::new();
    let mut e = engine_with(&fake, opts());
    let r = Request { switch: Some(false), ..text("we write a mess") };
    assert_eq!(suggest(&mut e, &r).plan, Plan::Mix);
    forget(&mut e);
    fake.fail(Some(Failure::Unavailable));
    let out = suggest(&mut e, &r);
    assert_eq!((out.plan, out.model.as_deref()), (Plan::Slm, Some("base")));
    assert!(e.llm_error().is_some());
}

#[test]
fn a_language_model_that_failed_is_left_alone_for_a_while() {
    let fake = Fake::new();
    let mut e = engine_with(&fake, opts());
    let now = Arc::new(Mutex::new(1000.0f64));
    let n2 = now.clone();
    e.set_clock(move || *n2.lock().unwrap());
    let r = Request { switch: Some(false), ..text("we write a mess") };
    suggest(&mut e, &r);
    forget(&mut e);
    fake.fail(Some(Failure::Unavailable));
    assert_eq!(suggest(&mut e, &r).plan, Plan::Slm, "fell back, and noted it");
    fake.fail(None);
    let n = fake.count();
    *now.lock().unwrap() += 10.0;
    assert_eq!(suggest(&mut e, &r).plan, Plan::Slm);
    assert_eq!(fake.count(), n, "the server is back, but is not asked yet");
    *now.lock().unwrap() += 25.0; // 30 s after the failure
    assert_eq!(suggest(&mut e, &r).plan, Plan::Mix);
    assert!(fake.count() > n);
}

#[test]
fn no_answer_for_one_prompt_does_not_switch_the_language_model_off() {
    let fake = Fake::new();
    let mut e = engine_with(&fake, opts());
    fake.fail(Some(Failure::NoAnswer));
    let r = Request { switch: Some(false), ..text("we write a mess") };
    assert_eq!(suggest(&mut e, &r).plan, Plan::Slm, "this suggestion comes from the small model");
    assert!(e.llm_error().is_some());
    assert_eq!(e.llm_down_until, 0.0);
    fake.fail(None);
    assert_eq!(suggest(&mut e, &r).plan, Plan::Mix);
}

#[test]
fn set_llm_swaps_the_language_model_without_loading_again() {
    let mut e = engine();
    let r = Request { switch: Some(false), ..text("we write a mess") };
    assert_eq!(suggest(&mut e, &r).plan, Plan::Slm);
    let fake = Fake::new();
    e.set_llm(fake.boxed());
    assert_eq!(suggest(&mut e, &r).plan, Plan::Mix);
    e.set_llm(None);
    assert_eq!(suggest(&mut e, &r).plan, Plan::Slm);
}

// ---- the session cache ----------------------------------------------------------------------------------------------------------------

fn set_fit(e: &mut Engine, plan: Plan, fit: CacheFit) {
    Arc::get_mut(e.rel.as_mut().unwrap()).expect("nothing else holds the release").cache_fits.insert(plan, fit);
}

#[test]
fn session_cache_steers_the_word() {
    let mut e = engine_opts(LoadOptions { max_tokens: 16, ..opts() }); // the tiny tokenizer cuts a word into many small tokens
    set_fit(&mut e, Plan::Slm, CacheFit { a: 8.0, b: 0.0, c: 8.0 }); // a cache that decides
    e.session("s1", &["please send the project plan".into(), "the project is attached".into()], None);
    let ask = |session: &str, cache: bool| Request {
        session: Some(session.into()),
        cache: Some(cache),
        next: Some(false),
        ..chat("could you open the proj")
    };
    let with = suggest(&mut e, &ask("s1", true));
    let without = suggest(&mut e, &ask("s1", false));
    assert_eq!(with.word, "ect");
    assert!(with.conf > 0.02);
    assert!(with.conf > without.conf);
    assert!(suggest(&mut e, &ask("unknown", true)).conf < with.conf);
}

#[test]
fn the_agents_reply_and_the_previous_message_feed_the_cache() {
    let mut e = engine_opts(LoadOptions { max_tokens: 16, ..opts() });
    set_fit(&mut e, Plan::Slm, CacheFit { a: 8.0, b: 0.0, c: 8.0 });
    let r = Request {
        reply: Some("The project is ready.".into()),
        prev: Some("send the project plan".into()),
        next: Some(false),
        ..chat("could you open the proj")
    };
    assert_eq!(suggest(&mut e, &r).word, "ect");
}

#[test]
fn sessions_are_least_recently_used_out() {
    let mut e = engine_opts(LoadOptions { sessions: 3, ..opts() });
    for s in ["a", "b", "c"] {
        e.session(s, &[format!("text {s}")], None);
    }
    e.session("a", &["text a again".into()], None); // a was used: b is now the oldest
    e.session("d", &["text d".into()], None);
    assert_eq!(e.session_texts.keys(), ["c", "a", "d"]);
    suggest(&mut e, &Request { session: Some("c".into()), next: Some(false), ..chat("the qu") }); // a suggest in c uses it too
    e.session("e", &["text e".into()], None);
    assert_eq!(e.session_texts.keys(), ["d", "c", "e"]);
    e.session("7", &["numbers are ids too".into()], None);
    e.session("7", &["again".into()], None);
    assert_eq!(e.session_texts.keys().iter().filter(|k| *k == "7").count(), 1);
    assert_eq!(e.session_texts.peek(&"7".to_string()), Some(&vec!["again".to_string()]));
    let mut e2 = engine_opts(LoadOptions { sessions: 2, ..opts() });
    for i in 0..4 {
        e2.session(&format!("s{i}"), &[format!("text {i}")], None);
    }
    assert_eq!(e2.session_texts.keys(), ["s2", "s3"]);
    assert_eq!(e2.session_low.len(), 2, "forgotten with its session");
}

#[test]
fn a_session_keeps_the_texts_apart_in_lower_case() {
    let mut e = engine();
    let t = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    e.session("s", &t(&["Agent TEXT", "My Words", "More"]), Some(&[false, true]));
    assert_eq!(e.session_low["s"], ("agent text".to_string(), "my words\nmore".to_string()), "a missing flag is the person's");
    e.session("s2", &t(&["A", "B"]), Some(&[true, false]));
    assert_eq!(e.session_low["s2"], ("b".to_string(), "a".to_string()));
    e.session("s3", &t(&["x", "", "y"]), Some(&[false, false, true]));
    assert_eq!(e.session_low["s3"], ("x".to_string(), "y".to_string()), "an empty text is left out, and the flags stay with their texts");
    e.session("s4", &t(&["e\u{301}"]), Some(&[false]));
    assert_eq!(e.session_texts.peek(&"s4".to_string()), Some(&vec!["\u{e9}".to_string()]), "kept in NFC");
}

#[test]
fn sessions_survive_a_load_and_are_replayed_into_the_cache() {
    let mut e = Engine::new();
    e.session("s", &["please send the project plan".into()], None); // before there is a release
    assert!(e.caches.is_none());
    e.load(&release(), None, None, &opts(), None, None).unwrap();
    assert!(e.caches.is_some());
    assert_eq!(e.session_texts.keys(), ["s"]);
}

#[test]
fn no_next_word_and_no_session_cache_inside_a_text() {
    let mut e = engine();
    e.session("s1", &["please send the project plan".into()], None);
    let r = Request { session: Some("s1".into()), cache: Some(true), next: Some(true), ..chat("we are writing a message to the as") };
    let inside = Request { after: Some(" and then more".into()), ..r.clone() };
    suggest(&mut e, &inside);
    assert_eq!(e.cache_states, 0, "the cache was not used");
    let out = suggest(&mut e, &inside);
    assert_eq!((out.next.as_str(), out.conf_next, out.show_next), ("", 0.0, false));
    suggest(&mut e, &r);
    assert!(e.cache_states > 0, "at the end of a line it is used");
}

#[test]
fn the_token_cache_is_bounded_by_characters() {
    let mut e = engine();
    e.enc.max_chars = 5000;
    for i in 0..20 {
        e.encode(&format!("word{i} ").repeat(150)).unwrap(); // about 900 characters each
    }
    assert!(e.enc.chars <= 5000);
    let total: usize = e.enc.lru.keys().iter().map(|k| k.chars().count()).sum();
    assert_eq!(e.enc.chars, total);
    assert!(e.enc.lru.len() > 0);
    let mut e = engine();
    e.enc.max_entries = 10;
    for i in 0..30 {
        e.encode(&format!("word number {i}")).unwrap();
    }
    assert_eq!(e.enc.lru.len(), 10);
}

// ---- calibration ----------------------------------------------------------------------------------------------------------------------

fn own_calibration() -> Calibration {
    serde_json::from_str(&std::fs::read_to_string(release().join("calibration.json")).unwrap()).unwrap()
}

#[test]
fn calibration_of_the_app_adds_thresholds_to_the_releases_own() {
    let own = own_calibration();
    let extra = cal(serde_json::json!({"mix": {"0.2": 0.05}, "llm": {"0.2": 0.07}, "slm": {"0.2": 0.04}}));
    let mut e = engine();
    let ask = Request { precision: Some(0.2), ..text("we are writing a message to the as") };
    let out = suggest(&mut e, &ask);
    assert_eq!(out.plan, Plan::Slm); // no language model: the small model's table
    assert!(near(out.theta, 0.1), "the release's own: 0.2 clamps to its 0.3 threshold");
    e.load(&release(), None, None, &opts(), Some(&extra), None).unwrap();
    assert_eq!(e.own_calibration(), Some(&own));
    let mut want = own["slm"].clone();
    want.insert("0.2".into(), 0.04);
    assert_eq!(e.calibration()["slm"], want);
    assert!(near(suggest(&mut e, &ask).theta, 0.04));
    assert!(
        near(suggest(&mut e, &Request { precision: Some(0.25), ..ask.clone() }).theta, 0.07),
        "halfway between 0.04 and the release's 0.1"
    );
    assert!(
        near(suggest(&mut e, &Request { precision: Some(0.4), ..ask.clone() }).theta, 0.15),
        "the release's own points are as they were"
    );
    assert!(near(suggest(&mut e, &text(&ask.text)).theta, 0.04), "the default precision is 0.2");
    // loaded again without them, it is the release's own table again
    e.load(&release(), None, None, &opts(), None, None).unwrap();
    assert_eq!(e.calibration(), &own);
    assert!(near(suggest(&mut e, &ask).theta, 0.1));
    // and again with them: the release's file was not changed by the first time
    e.load(&release(), None, None, &opts(), Some(&extra), None).unwrap();
    assert!(near(suggest(&mut e, &ask).theta, 0.04));
    assert_eq!(e.own_calibration(), Some(&own));
}

#[test]
fn a_threshold_of_the_request_is_used_for_its_plan_to_show_and_to_decode_on() {
    let t = tok();
    let fake = Fake::new();
    let mut e = engine_with(&fake, opts());
    let base = ids_of(&t, "\n\n").len() + ids_of(&t, "the quick").len();
    fake.script(llm_script(&t, " brown fox today", base));
    let ask = Request { next: Some(true), precision: Some(0.4), ..req(Surface::Doc, "the quick bro") };
    let theta = |plan: &str, v: f64| Some(BTreeMap::from([(plan.to_string(), v)]));
    let plain = suggest(&mut e, &ask);
    assert_eq!(plain.plan, Plan::Llm);
    assert!(near(plain.theta, 0.35) && plain.show && !plain.next.is_empty());
    // one over the word's confidence: hidden (the word is still answered), and no next word is decoded
    forget(&mut e);
    let n = fake.count();
    let high = suggest(&mut e, &Request { theta: theta("llm", 1.01), ..ask.clone() });
    let n_high = fake.count() - n;
    assert!(near(high.theta, 1.01));
    assert_eq!((high.show, high.next.as_str(), high.show_next), (false, "", false));
    assert_eq!((&high.word, high.conf), (&plain.word, plain.conf));
    forget(&mut e);
    let n = fake.count();
    let low = suggest(&mut e, &Request { theta: theta("llm", 0.0), ..ask.clone() });
    assert!(near(low.theta, 0.0) && low.show);
    assert_eq!(low.next, plain.next);
    assert!(fake.count() - n > n_high);
    // another plan's threshold, or one that is no number, leaves the release's
    for th in [theta("mix", 0.99), theta("llm", f64::NAN), Some(BTreeMap::new()), None] {
        assert!(near(suggest(&mut e, &Request { theta: th.clone(), ..ask.clone() }).theta, 0.35), "{th:?}");
    }
    let mut e = engine();
    assert!(near(suggest(&mut e, &Request { theta: theta("slm", 0.77), ..text("hello wor") }).theta, 0.77));
    assert!(near(suggest(&mut e, &text("hello wor")).theta, 0.1));
}

#[test]
fn a_load_that_fails_does_not_keep_the_added_thresholds() {
    let mut e = engine();
    let before = e.calibration().clone();
    let extra = cal(serde_json::json!({"slm": {"0.2": 0.01}}));
    assert!(e.load(&golden().join("missing"), None, None, &opts(), Some(&extra), None).is_err());
    assert_eq!(e.calibration(), &before);
    assert!(!e.calibration()["slm"].contains_key("0.2"));
    assert!(near(suggest(&mut e, &Request { precision: Some(0.2), ..text("the quick br") }).theta, 0.1));
}

#[test]
fn marg_is_the_default_and_never_under_the_greedy_confidence_of_the_same_word() {
    let fake = Fake::new();
    let g = |llm: bool| {
        let o = LoadOptions { word_conf: WordConf::Greedy, ..opts() };
        if llm { engine_with(&fake, o) } else { engine_opts(o) }
    };
    let m = |llm: bool| if llm { engine_with(&fake, opts()) } else { engine() };
    assert_eq!(LoadOptions::default().word_conf, WordConf::Marg);
    for llm in [false, true] {
        let (mut greedy, mut marg) = (g(llm), m(llm));
        greedy.session("s", &["the quick brown fox jumps".into()], None);
        marg.session("s", &["the quick brown fox jumps".into()], None);
        for t in ["the quick bro", "we are writing a message to the as", "please run the bu", "hello wor", "καλημέρα σας τι κ"]
        {
            for surface in [Surface::Chat, Surface::Text] {
                let theta = Some(BTreeMap::from([("mix".to_string(), 1.5), ("llm".to_string(), 1.5), ("slm".to_string(), 1.5)]));
                let ask = Request { session: Some("s".into()), theta, ..req(surface, t) };
                let (a, b) = (suggest(&mut greedy, &ask), suggest(&mut marg, &ask));
                assert_eq!(a.word, b.word, "the suggestion is the greedy one in both");
                assert!(b.conf >= a.conf - 1e-9 && b.conf <= 1.0, "{t}: {} {}", a.conf, b.conf);
            }
        }
    }
}

#[test]
fn marg_settles_show_the_same_way_at_every_threshold() {
    let mut e = engine_opts(LoadOptions { marg_min_mass: 0.0, ..opts() });
    let th = |v: f64| Some(BTreeMap::from([("slm".to_string(), v)]));
    for t in ["the quick bro", "we are writing a message to the as", "please run the bu", "thank you very m"] {
        let full = suggest(&mut e, &Request { next: Some(false), theta: th(2.0), ..text(t) }).conf;
        for v in [0.0, full / 2.0, full - 1e-6, full + 1e-6, (full * 2.0).min(1.0)] {
            let out = suggest(&mut e, &Request { next: Some(false), theta: th(v), ..text(t) });
            assert_eq!(out.show, full >= v, "{t} {v} {full}");
        }
    }
}

#[test]
fn a_marg_load_replaces_the_releases_table_with_the_apps_and_a_greedy_one_does_not() {
    let own = own_calibration();
    let table = cal(serde_json::json!({"mix": {"0.2": 0.5}, "llm": {"0.2": 0.6}, "slm": {"0.2": 0.7}}));
    let extra = cal(serde_json::json!({"slm": {"0.2": 0.04}}));
    let mut e = engine();
    e.load(&release(), None, None, &opts(), Some(&extra), Some(&table)).unwrap();
    assert_eq!(e.calibration(), &table, "not merged: the release's points are gone");
    assert_eq!(e.own_calibration(), Some(&own));
    assert!(near(suggest(&mut e, &Request { precision: Some(0.4), ..text("the quick br") }).theta, 0.7));
    let greedy = LoadOptions { word_conf: WordConf::Greedy, ..opts() };
    e.load(&release(), None, None, &greedy, Some(&extra), Some(&table)).unwrap();
    let mut want = own["slm"].clone();
    want.insert("0.2".into(), 0.04);
    assert_eq!(e.calibration()["slm"], want);
    e.load(&release(), None, None, &opts(), None, None).unwrap(); // marg with no table of the app's: the release's
    assert_eq!(e.calibration(), &own);
}

// ---- loading --------------------------------------------------------------------------------------------------------------------------

#[test]
fn a_load_that_fails_changes_nothing() {
    let mut e = engine();
    let (model, rel) = (e.base.as_ref().unwrap().model.clone(), e.rel.clone().unwrap());
    assert!(e.load(&golden().join("missing"), None, None, &opts(), None, None).is_err());
    assert!(Arc::ptr_eq(&e.base.as_ref().unwrap().model, &model));
    assert!(Arc::ptr_eq(e.rel.as_ref().unwrap(), &rel));
    assert!(e.suggest(&text("the quick br"), None).is_ok());
    // a release in another format
    let d = tempfile::tempdir().unwrap();
    for f in ["config.json", "tokenizer.json", "model.safetensors"] {
        std::fs::copy(release().join(f), d.path().join(f)).unwrap();
    }
    let cfg = std::fs::read_to_string(d.path().join("config.json")).unwrap().replace("hydor-suggest/1", "hydor-suggest/9");
    std::fs::write(d.path().join("config.json"), cfg).unwrap();
    let err = e.load(d.path(), None, None, &opts(), None, None).unwrap_err();
    assert!(err.to_string().contains("format"), "{err}");
    assert!(Arc::ptr_eq(e.rel.as_ref().unwrap(), &rel));
}

#[test]
fn a_release_without_weights_or_with_other_specials_is_refused() {
    let d = tempfile::tempdir().unwrap();
    for f in ["config.json", "tokenizer.json"] {
        std::fs::copy(release().join(f), d.path().join(f)).unwrap();
    }
    let mut e = Engine::new();
    assert!(e.load(d.path(), None, None, &opts(), None, None).unwrap_err().to_string().contains("model.safetensors"));
    std::fs::copy(release().join("model.safetensors"), d.path().join("model.safetensors")).unwrap();
    let cfg = std::fs::read_to_string(d.path().join("config.json")).unwrap().replace("\"<doc>\"", "\"<other>\"");
    std::fs::write(d.path().join("config.json"), cfg).unwrap();
    assert!(e.load(d.path(), None, None, &opts(), None, None).unwrap_err().to_string().contains("specials"));
    assert!(!e.is_loaded());
}

#[test]
fn loading_with_fix_makes_the_letters_and_the_scorer_and_without_it_does_not() {
    let mut e = engine_opts(LoadOptions { fix: true, ..opts() });
    assert!(e.rel.as_ref().unwrap().tokens.chars.get().is_some());
    assert!(e.scorer.is_some());
    let e2 = engine();
    assert!(e2.rel.as_ref().unwrap().tokens.chars.get().is_none());
    assert!(e2.scorer.is_none());
    // a fix asked for without the option still works: they are made when first needed
    let mut e3 = engine();
    let out = suggest(&mut e3, &Request { fix: true, want: Want::Fix, ..chat("hello recie") });
    assert_eq!((out.word.as_str(), out.show), ("", false));
    assert!(e3.scorer.is_some() || out.fix.is_none());
    let _ = &mut e;
}

#[test]
fn a_reload_keeps_the_models_that_did_not_change_and_drops_a_removed_personal_one() {
    let pd = personal(&[("ell_Grek", 3000)]);
    let mut e = Engine::new();
    e.load(&release(), Some(pd.path()), None, &opts(), None, None).unwrap();
    let (base, personal_model) = (e.base.as_ref().unwrap().model.clone(), e.personal.as_ref().unwrap().model.clone());
    let tokens = e.rel.as_ref().unwrap().tokens.clone();
    e.load(&release(), Some(pd.path()), None, &opts(), None, None).unwrap();
    assert!(Arc::ptr_eq(&e.base.as_ref().unwrap().model, &base));
    assert!(Arc::ptr_eq(&e.personal.as_ref().unwrap().model, &personal_model));
    assert!(Arc::ptr_eq(&e.rel.as_ref().unwrap().tokens, &tokens), "the tokenizer is the same file");
    let res = e.load(&release(), None, None, &opts(), None, None).unwrap();
    assert_eq!((res.model.as_str(), res.languages.len()), ("base", 0));
    assert!(e.personal.is_none());
    assert!(Arc::ptr_eq(&e.base.as_ref().unwrap().model, &base));
    assert_eq!(Arc::strong_count(&personal_model), 1, "let go of");
    assert_eq!(suggest(&mut e, &text("the quick br")).model.as_deref(), Some("base"));
    // another number of threads is another model
    e.load(&release(), None, None, &LoadOptions { threads: 2, ..opts() }, None, None).unwrap();
    assert!(!Arc::ptr_eq(&e.base.as_ref().unwrap().model, &base));
}

#[test]
fn a_broken_personal_model_leaves_the_base_one_running() {
    let pd = personal(&[("ell_Grek", 3000)]);
    std::fs::write(pd.path().join("model.safetensors"), b"not a model").unwrap();
    let mut e = Engine::new();
    let res = e.load(&release(), Some(pd.path()), None, &opts(), None, None).unwrap();
    assert_eq!((res.model.as_str(), res.languages.len()), ("base", 0));
    assert!(res.personal_error.is_some());
    assert_eq!(suggest(&mut e, &text("the quick br")).plan, Plan::Slm);
    // another vocabulary
    let pd = personal(&[]);
    let cfg = std::fs::read_to_string(pd.path().join("config.json")).unwrap().replace("\"vocab\": 430", "\"vocab\": 431");
    std::fs::write(pd.path().join("config.json"), cfg).unwrap();
    let res = e.load(&release(), Some(pd.path()), None, &opts(), None, None).unwrap();
    assert!(res.personal_error.unwrap().contains("vocabulary"));
    // a folder with no model of its own is not an error
    let empty = tempfile::tempdir().unwrap();
    let res = e.load(&release(), Some(empty.path()), None, &opts(), None, None).unwrap();
    assert_eq!((res.model.as_str(), res.personal_error), ("base", None));
}

// ---- the personal model ---------------------------------------------------------------------------------------------------------------

#[test]
fn personal_model_and_its_gate_are_used() {
    let pd = personal(&[("ell_Grek", 3000)]);
    let gate = serde_json::json!({"features": ["llm_entropy", "llm_maxp", "slm_entropy", "slm_maxp", "slm_unk", "log1p_pos", "word_start"],
        "w": [0, 0, 0, 0, 0, 0, 0], "b": 9.0, "mu": [0, 0, 0, 0, 0, 0, 0], "sd": [1, 1, 1, 1, 1, 1, 1]});
    std::fs::write(pd.path().join("gate.json"), gate.to_string()).unwrap();
    let mut e = Engine::new();
    let res = e.load(&release(), Some(pd.path()), None, &opts(), None, None).unwrap();
    assert_eq!((res.model.as_str(), res.languages.get("ell_Grek")), ("personal", Some(&3000)));
    assert_eq!(e.kind(), "personal");
    assert_ne!(e.personal.as_ref().unwrap().gate, e.base.as_ref().unwrap().gate);
    let mut base = engine();
    assert_eq!(base.kind(), "base");
    let a = suggest(&mut e, &text("the quick br"));
    let b = suggest(&mut base, &text("the quick br"));
    assert_ne!((a.word.as_str(), a.conf), (b.word.as_str(), b.conf));
}

#[test]
fn both_small_models_are_loaded_with_a_state_of_their_own() {
    let pd = personal(&[("eng_Latn", 3000)]);
    let e = personal_engine(pd.path(), &Fake::new(), opts());
    assert!(!Arc::ptr_eq(&e.base.as_ref().unwrap().model, &e.personal.as_ref().unwrap().model));
    assert_eq!((e.kind(), e.personal.as_ref().unwrap().languages.get("eng_Latn")), ("personal", Some(&3000)));
}

#[test]
fn a_language_the_person_writes_in_uses_the_personal_model_and_others_the_published_one() {
    let fake = Fake::new();
    let pd = personal(&[("eng_Latn", 2500), ("ell_Grek", 100)]); // Greek: too few of their tokens to count
    let mut e = personal_engine(pd.path(), &fake, opts());
    let c = |t: &str| Request { reply: Some(String::new()), ..chat(t) };
    let k = |o: &Answer| (o.lang.clone(), o.plan, o.model.clone());
    let out = suggest(&mut e, &c(&format!("{EN} th")));
    assert_eq!(k(&out), (Some("eng_Latn".into()), Plan::Mix, Some("personal".into())));
    let out = suggest(&mut e, &c(&format!("{EL} κα")));
    assert_eq!(k(&out), (Some("ell_Grek".into()), Plan::Mix, Some("base".into())), "the switch keeps its say");
    let out = suggest(&mut e, &c("the qu"));
    assert_eq!((out.lang, out.plan, out.model.as_deref()), (None, Plan::Mix, Some("personal")), "no confident guess: the personal one");
    assert_eq!(suggest(&mut e, &text("the quick br")).model.as_deref(), Some("personal"));
    // a document keeps its plan (Qwen3.5 alone), which uses no small model
    let out = suggest(&mut e, &req(Surface::Doc, &format!("{EN} th")));
    assert_eq!((out.plan, out.model), (Plan::Llm, None));
}

#[test]
fn a_language_not_written_in_follows_the_switch_with_the_published_model() {
    let fake = Fake::new();
    let pd = personal(&[("ell_Grek", 3000)]);
    let mut e = personal_engine(pd.path(), &fake, opts());
    let c = |t: &str| Request { reply: Some(String::new()), ..chat(t) };
    let out = suggest(&mut e, &c(&format!("{EN} th")));
    assert_eq!(
        (out.lang.as_deref(), out.plan, out.model),
        (Some("eng_Latn"), Plan::Llm, None),
        "the switch gives English to Qwen3.5 alone"
    );
    let out = suggest(&mut e, &Request { switch: Some(false), ..c(&format!("{EN} th")) });
    assert_eq!((out.plan, out.model.as_deref()), (Plan::Mix, Some("base")), "mixed with the published model");
    let out = suggest(&mut e, &c(&format!("{EL} κα")));
    assert_eq!((out.plan, out.model.as_deref()), (Plan::Mix, Some("personal")));
    // without the language model the small model answers alone: the published one outside the person's languages
    e.set_llm(None);
    let out = suggest(&mut e, &c(&format!("{EN} th")));
    assert_eq!((out.plan, out.model.as_deref()), (Plan::Slm, Some("base")));
    let out = suggest(&mut e, &c(&format!("{EL} κα")));
    assert_eq!((out.plan, out.model.as_deref()), (Plan::Slm, Some("personal")));
}

#[test]
fn the_published_model_answers_as_it_does_alone_and_the_personal_one_differently() {
    let pd = personal(&[("ell_Grek", 3000)]);
    let mut both = personal_engine(pd.path(), &Fake::new(), opts());
    both.set_llm(None);
    let mut alone = engine();
    let r = Request { reply: Some(String::new()), ..chat(&format!("{EN} th")) };
    let (a, b) = (suggest(&mut both, &r), suggest(&mut alone, &r));
    assert_eq!((a.model.as_deref(), b.model.as_deref()), (Some("base"), Some("base")));
    assert_eq!((a.word, a.conf, a.conf_next), (b.word, b.conf, b.conf_next));
    let c = suggest(&mut both, &Request { reply: Some(String::new()), ..chat(&format!("{EL} κα")) });
    assert_eq!(c.model.as_deref(), Some("personal"));
}

#[test]
fn each_small_model_keeps_its_own_state() {
    let pd = personal(&[("ell_Grek", 3000)]);
    let mut e = personal_engine(pd.path(), &Fake::new(), opts());
    e.set_llm(None);
    let c = |t: &str| Request { reply: Some(String::new()), ..chat(t) };
    suggest(&mut e, &c(&format!("{EN} th"))); // the published model
    let base_ids = e.base.as_ref().unwrap().runner.ids.clone();
    assert_eq!(e.personal.as_ref().unwrap().runner.ids, [vocab::BOS, vocab::DOC], "untouched by it");
    suggest(&mut e, &c(&format!("{EL} κα"))); // the personal one
    assert_eq!(e.base.as_ref().unwrap().runner.ids, base_ids, "and it did not touch the published one's");
    assert!(e.personal.as_ref().unwrap().runner.ids.len() > 2);
    let fed = e.base.as_ref().unwrap().runner.fed;
    suggest(&mut e, &c(&format!("{EN} th"))); // the same context again: no new tokens fed
    assert!(e.base.as_ref().unwrap().runner.fed - fed < base_ids.len());
}

// ---- inside a text --------------------------------------------------------------------------------------------------------------------

#[test]
fn the_threshold_is_at_least_that_of_precision_0_4() {
    let mut e = engine();
    let t = "we are writing a message to the as";
    let plain = suggest(&mut e, &Request { precision: Some(0.2), ..text(t) });
    let inside = suggest(&mut e, &Request { precision: Some(0.2), after: Some(" and more".into()), ..text(t) });
    assert!(near(plain.theta, 0.1));
    assert!(near(inside.theta, theta_for(e.calibration(), "slm", INSIDE_PRECISION)));
    assert!(inside.theta > plain.theta);
    assert_eq!(inside.show, inside.conf >= inside.theta);
    assert_eq!((inside.next.as_str(), inside.conf_next, inside.show_next), ("", 0.0, false), "no next word inside a text");
    let higher = suggest(&mut e, &Request { precision: Some(0.6), after: Some(" and more".into()), ..text(t) });
    assert!(near(higher.theta, theta_for(e.calibration(), "slm", 0.6)), "a higher setting is kept");
    let th = |v: f64| Some(BTreeMap::from([("slm".to_string(), v)]));
    let own = suggest(&mut e, &Request { after: Some(" and more".into()), theta: th(0.12), ..text(t) });
    assert!(near(own.theta, theta_for(e.calibration(), "slm", INSIDE_PRECISION)), "the person's own, fitted, is never below it");
    let own = suggest(&mut e, &Request { after: Some(" and more".into()), theta: th(0.9), ..text(t) });
    assert!(near(own.theta, 0.9));
}

#[test]
fn the_text_after_the_caret_as_tokens() {
    let mut e = engine();
    let ids = |e: &mut Engine, r: Request| e.after_ids(&r).unwrap().map(|a| a.to_vec());
    let a = |s: &str, apart: bool| Request { after: Some(s.into()), apart, ..Request::default() };
    assert_eq!(ids(&mut e, a(" and more", false)), Some(e.encode(" and more").unwrap()));
    assert_eq!(ids(&mut e, a("ld", true)), Some(e.encode(" ld").unwrap()), "a space before it: it is another word");
    assert_eq!(ids(&mut e, a("ld", false)), Some(e.encode("ld").unwrap()));
    assert_eq!(ids(&mut e, a(&"x".repeat(100), false)), Some(e.encode(&"x".repeat(48)).unwrap()), "its first 48 characters");
    assert_eq!(ids(&mut e, a("cafe\u{301} ok", false)), Some(e.encode("caf\u{e9} ok").unwrap()), "in NFC");
    for blank in ["", "   ", "\n", " \t\n"] {
        assert_eq!(ids(&mut e, a(blank, false)), None, "{blank:?}");
        assert_eq!(ids(&mut e, a(blank, true)), None, "{blank:?}");
    }
    assert_eq!(ids(&mut e, Request::default()), None);
}

#[test]
fn a_blank_text_after_is_none_at_all() {
    let mut e = engine();
    let r = Request {
        session: Some("s1".into()),
        cache: Some(true),
        next: Some(true),
        precision: Some(0.2),
        ..chat("we are writing a message to the as")
    };
    let a = suggest(&mut e, &r);
    for blank in ["", "  ", "\n"] {
        let mut b = suggest(&mut e, &Request { after: Some(blank.into()), ..r.clone() });
        let mut a = a.clone();
        (a.ms, b.ms) = (Millis::default(), Millis::default());
        assert_eq!(a, b, "{blank:?}");
    }
}

// ---- words typed wrong ----------------------------------------------------------------------------------------------------------------

/// What the stand-in saw of a call.
#[derive(Clone, Debug)]
struct Call {
    open: bool,
    typed: String,
    start: usize,
    lead: String,
    tail: String,
    has_large: bool,
    lang: Option<String>,
    small_len: usize,
    small_once: bool,
    large_len: usize,
    large_sum: f64,
}

const RIGHT: [&str; 5] = ["hello", "say", "the", "quick", "world"]; // words the stand-ins find nothing wrong with, and do not count

/// The check replaced by a stand-in that records what it was given and returns a fix (or none).
fn stub(e: &mut Engine, word: &'static str, result: bool) -> Arc<Mutex<Vec<Call>>> {
    let calls: Arc<Mutex<Vec<Call>>> = Arc::default();
    let c = calls.clone();
    e.stub = Some(Box::new(move |open, target, small, large, lang| {
        if RIGHT.contains(&target.typed.to_lowercase().as_str()) {
            return Ok(None);
        }
        let row = small.row(&[])?;
        let again = small.row(&[])?;
        let _ = small.row(&[5])?;
        let (large_len, large_sum, has_large) = match large {
            Some(l) => {
                let r = l.row(&[])?;
                (r.len(), r.iter().map(|&x| x as f64).sum(), true)
            }
            None => (0, 0.0, false),
        };
        c.lock().unwrap().push(Call {
            open,
            typed: target.typed.clone(),
            start: target.start,
            lead: target.lead.clone(),
            tail: target.tail.clone(),
            has_large,
            lang: lang.map(String::from),
            small_len: row.len(),
            small_once: Arc::ptr_eq(&row, &again),
            large_len,
            large_sum,
        });
        Ok(result.then(|| Fix { word: word.to_string(), conf: 0.91234567 }))
    }));
    calls
}

fn fixing(e: &mut Engine, r: Request) -> Answer {
    suggest(e, &Request { fix: true, ..r })
}

/// Nothing is shown, so a word being typed may be looked at.
fn hide() -> Option<BTreeMap<String, f64>> {
    Some(BTreeMap::from([("slm".to_string(), 1.1)]))
}

fn fix_engine() -> Engine {
    engine_opts(LoadOptions { fix: true, ..opts() })
}

fn fa(back: usize, typed: &str, word: &str, open: bool) -> FixAnswer {
    FixAnswer { back, typed: typed.into(), word: word.into(), conf: 0.9123, open }
}

#[test]
fn the_word_before_the_one_being_typed_is_looked_at_once_and_told_until_there_is_something_newer() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", true);
    let ask = |e: &mut Engine, t: &str, want: Want| fixing(e, Request { theta: hide(), want, ..chat(t) }).fix;
    let seen = |calls: &Arc<Mutex<Vec<Call>>>| calls.lock().unwrap().iter().map(|c| (c.open, c.typed.clone())).collect::<Vec<_>>();
    // the word was finished while a request was out: the next one is about the first letter of the word after it
    assert_eq!(ask(&mut e, "hello teh w", Want::All), Some(fa(5, "teh", "the", false)));
    assert_eq!(seen(&calls), [(false, "teh".to_string())]);
    assert_eq!(ask(&mut e, "hello teh wo", Want::All), Some(fa(6, "teh", "the", false)), "told again, from where it is now");
    assert_eq!(calls.lock().unwrap().len(), 1, "but worked out once");
    // something newer to tell comes first
    assert_eq!(ask(&mut e, "hello teh wrold", Want::All).unwrap().typed, "wrold");
    assert_eq!(seen(&calls), [(false, "teh".to_string()), (true, "wrold".to_string())]);
    // a finished word is remembered where it stands, and looked at afresh elsewhere
    let n = calls.lock().unwrap().len();
    assert_eq!(ask(&mut e, "hello teh ", Want::Fix).unwrap().back, 4);
    assert_eq!(calls.lock().unwrap().len(), n, "the same word at the same place: remembered from when it was the word before");
    assert!(ask(&mut e, "the quick teh ", Want::Fix).is_some());
    assert_eq!(calls.lock().unwrap().len(), n + 1, "another place, another look");
}

#[test]
fn a_word_found_right_is_remembered_as_right() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", false);
    for _ in 0..3 {
        let out = fixing(&mut e, Request { want: Want::Fix, ..chat("hello wrold ") });
        assert!(out.fix.is_none());
    }
    assert_eq!(calls.lock().unwrap().len(), 1);
    e.load(&release(), None, None, &LoadOptions { fix: true, ..opts() }, None, None).unwrap();
    fixing(&mut e, Request { want: Want::Fix, ..chat("hello wrold ") });
    assert_eq!(calls.lock().unwrap().len(), 2, "a load forgets");
}

#[test]
fn a_look_cut_short_is_not_remembered() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", false);
    let c2 = calls.clone();
    let cancelled = move || !c2.lock().unwrap().is_empty(); // cancelled while the check was going on
    let r = Request { fix: true, want: Want::Fix, ..chat("hello wrold ") };
    assert!(matches!(e.suggest(&r, Some(&cancelled)), Err(Error::Cancelled)));
    assert_eq!(calls.lock().unwrap().len(), 1);
    e.suggest(&r, None).unwrap();
    assert_eq!(calls.lock().unwrap().len(), 2);
}

#[test]
fn a_cancelled_request_raises_before_the_check() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", true);
    let r = Request { want: Want::Fix, fix: true, ..chat("hello teh ") };
    assert!(matches!(e.suggest(&r, Some(&|| true)), Err(Error::Cancelled)));
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn a_fix_comes_with_the_rows_of_the_small_model() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", true);
    let out = fixing(&mut e, chat("hello teh "));
    assert_eq!(out.fix, Some(fa(4, "teh", "the", false)));
    let json = serde_json::to_value(&out.fix).unwrap();
    assert!(json.get("open").is_none());
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    let c = &calls[0];
    assert!(!c.open);
    assert_eq!((c.typed.as_str(), c.start, c.lead.as_str(), c.tail.as_str()), ("teh", 6, " ", " "));
    assert!(!c.has_large, "no language model: none");
    assert!(c.lang.is_none() || c.lang.is_some());
    assert_eq!(c.small_len, V);
    assert!(c.small_once, "a row is made once");
    for k in ["word", "next", "conf", "conf_next", "theta", "show", "show_next", "plan", "ms"] {
        assert!(serde_json::to_value(&out).unwrap().get(k).is_some(), "{k}");
    }
}

#[test]
fn without_the_fix_flag_nothing_is_looked_at() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", true);
    assert!(suggest(&mut e, &chat("hello teh ")).fix.is_none());
    assert!(suggest(&mut e, &Request { fix: false, ..chat("hello teh ") }).fix.is_none());
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn none_from_the_check_is_no_fix_key() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", false);
    let out = fixing(&mut e, chat("hello teh "));
    assert_eq!(calls.lock().unwrap().len(), 1);
    assert!(out.fix.is_none());
    assert!(serde_json::to_value(&out).unwrap().get("fix").is_none());
}

#[test]
fn the_language_model_is_given_when_there_is_one() {
    let fake = Fake::new();
    let mut e = engine_with(&fake, LoadOptions { fix: true, ..opts() });
    let calls = stub(&mut e, "the", true);
    let out = fixing(&mut e, chat("hello teh "));
    let calls = calls.lock().unwrap();
    assert!(calls[0].has_large);
    assert_eq!(calls[0].large_len, V);
    assert!((calls[0].large_sum - 1.0).abs() < 1e-2);
    assert!(fake.count() > 0);
    assert!(out.fix.is_some());
    assert!(out.ms.llm > 0.0);
}

#[test]
fn want_fix_alone_gives_no_word_and_decodes_nothing() {
    let mut e = fix_engine();
    stub(&mut e, "the", true);
    let out = suggest(&mut e, &Request { after: Some(" more".into()), want: Want::Fix, fix: true, ..chat("hello teh") });
    assert_eq!((out.word.as_str(), out.next.as_str(), out.conf, out.conf_next, out.show, out.show_next), ("", "", 0.0, 0.0, false, false));
    assert_eq!(out.fix, Some(fa(3, "teh", "the", false)));
    assert_eq!(out.rows, 0, "no row of any model was made for a word");
}

#[test]
fn want_fix_looks_at_a_word_the_caret_rests_at_as_finished() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", true);
    fixing(&mut e, Request { want: Want::Fix, ..chat("hello recie") });
    assert!(!calls.lock().unwrap().last().unwrap().open);
    fixing(&mut e, Request { theta: hide(), ..chat("hello recie") });
    assert!(calls.lock().unwrap().last().unwrap().open, "asked with the word: it may be still being typed");
}

#[test]
fn a_word_being_typed_comes_back_open_and_only_when_nothing_is_shown() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "receive", true);
    let out = fixing(&mut e, Request { theta: hide(), ..chat("hello recie") });
    assert_eq!(out.fix, Some(fa(5, "recie", "receive", true)));
    assert!(calls.lock().unwrap().last().unwrap().open);
    // a suggestion for the word is shown (the word that begins so is likely): not a fix as well
    let n = calls.lock().unwrap().len();
    let th = Some(BTreeMap::from([("slm".to_string(), 0.0)]));
    let shown = fixing(&mut e, Request { theta: th, ..chat("hello recie") });
    assert!(shown.show);
    if !shown.word.is_empty() {
        assert!(shown.fix.is_none());
        assert_eq!(calls.lock().unwrap().len(), n);
    }
    for word in ["ing", ""] {
        let n = calls.lock().unwrap().len();
        let mut made = empty_answer();
        (made.word, made.conf, made.theta, made.show) = (word.to_string(), 0.9, 0.1, true);
        e.word_stub = Some(made);
        let out = fixing(&mut e, chat("hello recie"));
        e.word_stub = None;
        if !word.is_empty() {
            assert!(out.fix.is_none(), "a word that begins so is likely");
            assert_eq!(calls.lock().unwrap().len(), n);
        } else {
            let calls = calls.lock().unwrap();
            assert_eq!(
                (calls.last().unwrap().open, calls.len()),
                (false, n + 1),
                "the suggestion takes it for whole: looked at as a finished word"
            );
            assert_eq!(out.fix.unwrap().typed, "recie");
        }
    }
}

#[test]
fn a_word_needs_four_letters_to_be_looked_at_while_it_is_typed() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", true);
    for (t, looked) in [("hello rec", false), ("hello reci", true), ("hello recie", true)] {
        let n = calls.lock().unwrap().len();
        fixing(&mut e, Request { theta: hide(), ..chat(t) });
        assert_eq!(calls.lock().unwrap().len() > n, looked, "{t}");
    }
    let n = calls.lock().unwrap().len();
    fixing(&mut e, Request { theta: hide(), ..chat("hello rec ") });
    assert!(calls.lock().unwrap().len() > n, "a finished word of three letters is looked at");
}

#[test]
fn text_that_is_not_in_nfc_gives_no_fix() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", true);
    assert!(fixing(&mut e, chat("hello te\u{301}h ")).fix.is_none());
    assert!(fixing(&mut e, Request { after: Some(" cafe\u{301}".into()), ..chat("hello teh") }).fix.is_none());
    assert!(calls.lock().unwrap().is_empty());
    fixing(&mut e, Request { after: Some(" caf\u{e9}".into()), ..chat("hello teh ") });
    assert_eq!(calls.lock().unwrap().len(), 1);
}

#[test]
fn back_counts_utf16_units() {
    assert_eq!(["", "abc", "\u{e9}", "\u{1f600}", "a\u{1f600}b", "\u{1d41a}"].map(utf16_len), [0, 3, 1, 2, 4, 2]);
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", true);
    let word = "t\u{1d41a}h"; // an astral letter (mathematical bold small a) inside the word
    let out = fixing(&mut e, chat(&format!("hello {word} ")));
    assert!(!calls.lock().unwrap().is_empty(), "the word is one to look at");
    let fix = out.fix.unwrap();
    assert_eq!(fix.back, 5, "the page counts UTF-16 units: four characters, five units");
    assert_eq!(fix.typed, word);
}

#[test]
fn back_when_the_caret_is_inside_the_word() {
    let mut e = fix_engine();
    stub(&mut e, "the", true);
    let out = fixing(&mut e, Request { after: Some("ld more".into()), want: Want::Fix, ..chat("hello wr") });
    let fix = out.fix.unwrap();
    assert_eq!((fix.back, fix.typed.as_str()), (2, "wrld"));
}

#[test]
fn words_the_others_wrote_are_known_and_give_none() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", true);
    let t = "hello teh ";
    let len = |c: &Arc<Mutex<Vec<Call>>>| c.lock().unwrap().len();
    for (extra, looked) in [
        (Request { reply: Some("Use the teh option.".into()), ..chat(t) }, false),
        (Request { prev: Some("teh teh".into()), ..chat(t) }, false),
        (Request { doc: Some("teh teh".into()), ..chat(t) }, false),
    ] {
        let n = len(&calls);
        fixing(&mut e, extra);
        assert_eq!(len(&calls) > n, looked);
    }
    let n = len(&calls);
    fixing(&mut e, Request { prev: Some("once teh".into()), ..chat(t) });
    assert_eq!(len(&calls), n + 1, "once in what the person wrote is not enough");
    fixing(&mut e, chat("teh teh teh "));
    assert_eq!(len(&calls), n + 1, "twice before it in the text itself is");
    fixing(&mut e, Request { after: Some(" and teh".into()), want: Want::Fix, ..chat("hello teh") });
    assert_eq!(len(&calls), n + 2, "one more after the caret is only one more");
}

#[test]
fn a_session_knows_which_texts_the_person_wrote() {
    let mut e = fix_engine();
    let calls = stub(&mut e, "the", true);
    let len = |c: &Arc<Mutex<Vec<Call>>>| c.lock().unwrap().len();
    let ask = |e: &mut Engine, s: &str| fixing(e, Request { session: Some(s.into()), ..chat("hello teh ") });
    let t = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    e.session("s", &t(&["teh is here", "ok"]), Some(&[false, true])); // an agent wrote it
    ask(&mut e, "s");
    assert_eq!(len(&calls), 0);
    e.session("s", &t(&["teh is here", "ok"]), Some(&[true, true])); // the person did, once
    ask(&mut e, "s");
    assert_eq!(len(&calls), 1);
    e.session("s", &t(&["teh is here and teh", "ok"]), Some(&[true, true])); // twice
    ask(&mut e, "s");
    assert_eq!(len(&calls), 1);
    e.session("s", &t(&["teh is here"]), None); // nobody knows: as the person's
    e.looked.clear();
    ask(&mut e, "s");
    assert_eq!(len(&calls), 2);
    e.looked.clear(); // (the same word at the same place is remembered)
    ask(&mut e, "other");
    assert_eq!(len(&calls), 3, "another session does not know it");
}

#[test]
fn a_language_model_that_stops_answering_during_a_fix_falls_back_to_the_small_model() {
    let fake = Fake::new();
    let mut e = engine_with(&fake, LoadOptions { fix: true, ..opts() });
    let calls = stub(&mut e, "the", true);
    let now = Arc::new(Mutex::new(1000.0f64));
    let n2 = now.clone();
    e.set_clock(move || *n2.lock().unwrap());
    let r = Request { fix: true, want: Want::Fix, ..chat("hello teh ") }; // the fix alone: the word's own decoding does not meet the failure first
    let larges = |c: &Arc<Mutex<Vec<Call>>>| c.lock().unwrap().iter().map(|c| c.has_large).collect::<Vec<_>>();
    assert!(suggest(&mut e, &r).fix.is_some());
    assert_eq!(larges(&calls), [true], "the language model answers");
    fake.fail(Some(Failure::Unavailable));
    calls.lock().unwrap().clear();
    e.looked.clear(); // (the same word at the same place is remembered)
    let out = suggest(&mut e, &r);
    // the stand-in asks the language model for a row, which fails: the check is made again from the small model alone (it is only
    // recorded once the language model has answered, so the first of the two calls leaves no trace)
    assert_eq!(larges(&calls), [false]);
    assert_eq!(out.fix.unwrap().word, "the");
    assert!(e.llm_error().is_some());
    assert!(e.llm_down_until > *now.lock().unwrap());
    calls.lock().unwrap().clear();
    e.looked.clear();
    assert!(suggest(&mut e, &r).fix.is_some());
    assert_eq!(larges(&calls), [false], "and it is not asked again for a while");
    fake.fail(None);
    *now.lock().unwrap() += 31.0;
    calls.lock().unwrap().clear();
    e.looked.clear();
    suggest(&mut e, &r);
    assert!(larges(&calls)[0], "later it is tried again");
}

#[test]
fn a_check_that_fails_never_loses_the_word_and_is_kept_in_last_fix_error() {
    let mut e = fix_engine();
    e.stub = Some(Box::new(|_, _, _, _, _| Err(Error::Model("the check broke".into()))));
    let out = fixing(&mut e, chat("we are writing a mesage "));
    assert!(out.fix.is_none());
    assert!(!out.word.is_empty() || out.rows > 0, "the word was decoded");
    assert_eq!(e.last_fix_error(), Some("the check broke"));
    suggest(&mut e, &chat("we are writing a mesage "));
    assert_eq!(e.last_fix_error(), Some("the check broke"), "a request that looks for no fix leaves it");
    e.stub = None;
    fixing(&mut e, chat("we are writing a mesage "));
    assert_eq!(e.last_fix_error(), None);
}

#[test]
fn a_caret_between_two_apostrophes_gives_an_answer() {
    let mut e = fix_engine();
    let out = fixing(&mut e, Request { after: Some("'hello".into()), ..chat("say '") });
    assert!(out.ms.total >= 0.0);
}

#[test]
fn the_answer_is_json() {
    let mut e = fix_engine();
    stub(&mut e, "the", true);
    let out = fixing(&mut e, chat("hello teh "));
    let v: serde_json::Value = serde_json::from_str(&serde_json::to_string(&out).unwrap()).unwrap();
    assert_eq!(v["fix"]["word"], "the");
    let back: Answer = serde_json::from_value(v).unwrap();
    assert_eq!(back.fix, out.fix);
}

#[test]
fn the_real_check_runs_on_the_tiny_model_without_error() {
    let mut e = fix_engine();
    for t in ["hello recieve ", "hello recie", "we are writing a mesage ", "the quick brown fox"] {
        let out = fixing(&mut e, Request { theta: hide(), ..chat(t) });
        assert_eq!(e.last_fix_error(), None, "{t}");
        if let Some(f) = out.fix {
            assert!((0.0..=1.0).contains(&f.conf));
        }
    }
    let fake = Fake::new();
    let mut e = engine_with(&fake, LoadOptions { fix: true, ..opts() });
    for t in ["hello recieve ", "we are writing a mesage "] {
        fixing(&mut e, Request { theta: hide(), ..chat(t) });
        assert_eq!(e.last_fix_error(), None, "{t}");
    }
}

// ---- what a request may hold (worker.py) ----------------------------------------------------------------------------------------------

#[test]
fn non_ascii_text_goes_through() {
    let mut e = engine();
    let out = suggest(&mut e, &text("ευχαριστώ πολύ για τη βοή"));
    assert!(out.word.chars().count() < 100);
    let out = suggest(&mut e, &text("\u{1f600} caf\u{e9} \u{65e5}\u{672c}\u{8a9e} wor"));
    assert!(out.ms.total >= 0.0);
}

#[test]
fn requests_come_as_json_and_answers_go_back_as_json() {
    let mut e = fix_engine();
    let r: Request = serde_json::from_str(
        r#"{"surface":"chat","text":"hello recie","reply":"Hi","session":"s","fix":true,"precision":0.3,"next":true,"theta":{"slm":1.1},"typed_words":5}"#,
    )
    .unwrap();
    let out = e.suggest(&r, None).unwrap();
    let text = serde_json::to_string(&out).unwrap();
    assert!(!text.contains("NaN"));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(v["theta"].as_f64().unwrap() > 1.0 && v["ms"]["total"].is_number());
}

#[test]
fn the_engine_can_be_sent_to_another_thread() {
    fn send<T: Send>() {}
    send::<Engine>();
}

#[test]
fn the_lru_forgets_the_oldest_and_a_use_makes_an_entry_the_newest() {
    let mut l: Lru<u32, &str> = Lru::new();
    for (k, v) in [(1, "a"), (2, "b"), (3, "c")] {
        l.insert(k, v);
    }
    assert_eq!(l.get(&1), Some(&"a"));
    assert_eq!(l.keys(), [2, 3, 1]);
    l.insert(2, "bb");
    assert_eq!(l.keys(), [3, 1, 2]);
    assert_eq!(l.pop_oldest(), Some((3, "c")));
    assert_eq!(l.remove(&1), Some("a"));
    assert_eq!((l.len(), l.peek(&2)), (1, Some(&"bb")));
    l.clear();
    assert_eq!(l.len(), 0);
}

#[test]
fn a_request_for_the_word_list_does_nothing_without_one_and_a_bad_list_is_refused() {
    let mut e = engine();
    let plain = suggest(&mut e, &text("The quick brown fox jumps over the la"));
    let asked = suggest(&mut e, &Request { words: Some(WordsOptions::default()), ..text("The quick brown fox jumps over the la") });
    assert_eq!((plain.word.clone(), plain.conf), (asked.word, asked.conf));
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("words.bin");
    std::fs::write(&bad, b"not a list").unwrap();
    assert!(e.load_word_list(Some(&bad)).is_err());
    assert!(e.words.is_none(), "a list that cannot be read leaves none");
    e.load_word_list(None).unwrap();
}

#[test]
fn the_language_models_answers_are_kept_for_the_next_request_of_the_same_context() {
    let fake = Fake::new();
    let mut e = engine_with(&fake, opts());
    let r = Request { switch: Some(false), ..text("we write a mess") };
    let a = suggest(&mut e, &r);
    let n = fake.count();
    assert!(n > 0);
    let b = suggest(&mut e, &r);
    assert_eq!(fake.count(), n, "the same prompts again are not asked");
    assert_eq!((a.word.clone(), a.conf), (b.word, b.conf));
    assert!(e.tops.len() <= TOPS_KEPT);
    e.set_llm(fake.boxed());
    assert_eq!(e.tops.len(), 0, "another language model: nothing of the old one's is kept");
}
