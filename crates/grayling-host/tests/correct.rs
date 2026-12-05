//! `correct` through the socket: the answers and the reasons for none, and the engine's queue: a correction goes after every suggestion,
//! gives way to one, and is dropped by a newer request of its box.
#![cfg(unix)]

mod common;

use std::time::Duration;

use common::*;
use grayling_host::testing::Fakes;
use grayling_protocol::messages::*;
use serde_json::json;

const SECS: Duration = Duration::from_secs(5);

fn creq(text: &str, tab: Option<&str>) -> CorrectRequest {
    CorrectRequest { text: text.into(), tab: tab.map(Into::into), ..Default::default() }
}

fn why(r: Corrected) -> String {
    match r {
        Corrected::None(w) => w,
        Corrected::Correction(c) => panic!("a correction: {}", c.text),
    }
}

fn got(r: Corrected) -> Correction {
    match r {
        Corrected::Correction(c) => *c,
        Corrected::None(w) => panic!("none: {w}"),
    }
}

#[test]
fn a_sentence_is_corrected_and_the_edits_are_for_the_text_asked_about() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let text = "i will definately recieve it.";
    let a = got(c.correct(&creq(text, None)).unwrap());
    assert_eq!(a.text, "I will definitely receive it.");
    assert_eq!(apply_edits(text, &a.edits), a.text);
    assert_eq!(
        a.edits.iter().map(|e| (e.start, e.end, e.kind.as_str())).collect::<Vec<_>>(),
        [(0, 1, "case"), (7, 17, "slip_nonword"), (18, 25, "slip_nonword")]
    );
    // improve
    let a = got(c
        .correct(&CorrectRequest { text: "That is a very good plan.".into(), mode: CorrectMode::Improve, ..Default::default() })
        .unwrap());
    assert_eq!(a.text, "That is a great plan.");
    // nothing to change, and nothing written
    assert_eq!(why(c.correct(&creq("The cat sat on the mat.", None)).unwrap()), "nothing to fix");
    assert_eq!(why(c.correct(&creq("  ", None)).unwrap()), "nothing to fix");
}

#[test]
fn what_the_wire_looks_like_and_a_text_that_is_too_long_is_refused() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let mut raw = Raw::connect(&host.paths);
    raw.hello("raw");
    raw.send_json(json!({"id": 5, "op": "correct", "text": "teh cat sat.", "mode": "fix", "before": "Hello. ", "lang": "en"}));
    let a = raw.recv().unwrap();
    assert_eq!(a["id"], 5);
    assert_eq!(a["text"], "The cat sat.");
    assert_eq!(a["edits"], json!([{"start": 0, "end": 3, "replacement": "The", "kind": "slip_nonword"}]));
    assert!(a["ms"]["total"].is_number());
    raw.send_json(json!({"id": 6, "op": "correct", "text": "x".repeat(401)}));
    let e = raw.recv().unwrap();
    assert_eq!(e["id"], 6);
    assert_eq!(e["error"]["code"], "bad");
    raw.send_json(json!({"id": 7, "op": "correct", "text": "a", "mode": "shout"}));
    assert_eq!(raw.recv().unwrap()["error"]["code"], "bad");
    raw.send_json(json!({"id": 8, "op": "correct", "text": "teh"}));
    assert_eq!(raw.recv().unwrap()["text"], "The");
    raw.send_json(json!({"id": 9, "op": "correct", "text": "All fine."}));
    assert_eq!(raw.recv().unwrap(), json!({"id": 9, "none": "nothing to fix"}));
}

#[test]
fn without_the_adapter_it_says_so() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.correct_llm.store(false, std::sync::atomic::Ordering::SeqCst);
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    assert_eq!(why(c.correct(&creq("teh cat", None)).unwrap()), "no language model");
}

#[test]
fn a_correction_goes_after_the_suggestions_that_are_waiting() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|_| Duration::from_millis(150));
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let (_, s1) = c.suggest_async(&req_tab("one", "a")).unwrap();
    assert!(fakes.script.wait_for("suggest:one", SECS).is_some());
    // a correction, then two suggestions of other boxes: the suggestions run first
    let (_, k) = c.correct_async(&creq("teh cat", Some("k"))).unwrap();
    let (_, s2) = c.suggest_async(&req_tab("two", "b")).unwrap();
    let (_, s3) = c.suggest_async(&req_tab("three", "c")).unwrap();
    s1.recv().unwrap().unwrap();
    s2.recv().unwrap().unwrap();
    s3.recv().unwrap().unwrap();
    // (the correction was cancelled to let the suggestions through only if it had begun: it had not)
    assert_eq!(got(k.recv().unwrap().unwrap()).text, "The cat");
    let log = fakes.script.log();
    let order: Vec<_> = log.iter().filter(|l| l.starts_with("suggest:") || l.starts_with("correct:")).cloned().collect();
    assert_eq!(order, ["suggest:one", "suggest:two", "suggest:three", "correct:teh cat"], "{log:?}");
}

#[test]
fn a_suggestion_cancels_the_correction_that_is_decoding() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|t| if t.starts_with("teh") { Duration::from_secs(30) } else { Duration::from_millis(20) });
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    // another box: busy
    let (_, k) = c.correct_async(&creq("teh cat", Some("k"))).unwrap();
    assert!(fakes.script.wait_for("correct:teh cat", SECS).is_some());
    let t0 = std::time::Instant::now();
    let s = c.suggest(&req_tab("hello", "other")).unwrap();
    assert!(matches!(s, Suggestion::Answer(_)));
    assert!(t0.elapsed() < Duration::from_secs(2), "the suggestion waited for the correction: {:?}", t0.elapsed());
    assert_eq!(why(k.recv().unwrap().unwrap()), "busy");
    assert!(fakes.script.log().contains(&"correct-cancelled:teh cat".to_string()));
    // the same box: the person typed on, dropped
    let (_, k) = c.correct_async(&creq("teh dog", Some("k"))).unwrap();
    assert!(fakes.script.wait_for("correct:teh dog", SECS).is_some());
    c.suggest(&req_tab("hello again", "k")).unwrap();
    assert_eq!(why(k.recv().unwrap().unwrap()), "dropped");
}

#[test]
fn a_newer_correction_of_the_box_drops_the_one_before_and_a_cancel_stops_it() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|t| if t.starts_with("teh") { Duration::from_secs(30) } else { Duration::from_millis(20) });
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let (_, one) = c.correct_async(&creq("teh one", Some("k"))).unwrap();
    assert!(fakes.script.wait_for("correct:teh one", SECS).is_some());
    let (_, two) = c.correct_async(&creq("recieve two", Some("k"))).unwrap();
    assert_eq!(why(one.recv().unwrap().unwrap()), "dropped");
    assert_eq!(got(two.recv().unwrap().unwrap()).text, "Receive two");
    // a cancel by id
    let (id, three) = c.correct_async(&creq("teh three", Some("j"))).unwrap();
    assert!(fakes.script.wait_for("correct:teh three", SECS).is_some());
    c.cancel(id).unwrap();
    assert_eq!(why(three.recv().unwrap().unwrap()), "dropped");
}

#[test]
fn a_correction_that_waits_too_long_behind_suggestions_is_busy() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|_| Duration::from_millis(400));
    let mut t = quiet();
    t.worker.queue = Duration::from_millis(250);
    let host = start(h.path(), &fakes, t);
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let (_, s1) = c.suggest_async(&req_tab("one", "a")).unwrap();
    assert!(fakes.script.wait_for("suggest:one", SECS).is_some());
    let (_, k) = c.correct_async(&creq("teh cat", Some("k"))).unwrap();
    assert_eq!(why(k.recv().unwrap().unwrap()), "busy");
    s1.recv().unwrap().unwrap();
}

#[test]
fn before_the_engine_is_loaded_it_says_why() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    // not loaded yet: the same reasons as a suggestion (it starts the load)
    let first = why(c.correct(&creq("teh cat", None)).unwrap());
    assert!(["starting", "failed", "memory"].contains(&first.as_str()), "{first}");
}
