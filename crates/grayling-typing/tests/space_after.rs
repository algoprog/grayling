//! The space after a word that Tab or → takes: every case of `golden/space_after_cases.json` (the same file the TypeScript runs in
//! `packages/grayling/test/space-after.test.ts`): what the key puts in, what shows after it, and what the next keys do to the text.
mod common;

use common::{AnsExt, Rig, all, ans};
use grayling_typing::Key;
use grayling_typing::logic::{Gate, Grey};
use grayling_typing::types::Answer;
use serde_json::Value;

fn cases() -> Vec<Value> {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/space_after_cases.json")).unwrap();
    serde_json::from_str::<Value>(&text).unwrap()["cases"].as_array().unwrap().clone()
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn answer_of(c: &Value) -> Answer {
    let a = &c["answer"];
    let mut r = ans().w(s(&a["word"])).n(s(&a["next"]));
    r.show_next = !s(&a["next"]).is_empty();
    r.lang = a["lang"].as_str().map(str::to_string);
    r
}

/// The box as the case says, after its last character was typed and the engine answered for it.
fn rig_of(c: &Value) -> Rig {
    let (before, after) = (s(&c["before"]), s(&c["after"]));
    let last = before.chars().next_back().unwrap();
    let head = &before[..before.len() - last.len_utf8()];
    let gate = Gate { space_after: c["setting"].as_bool().unwrap_or(true), ..all() };
    let mut r = Rig::new(&format!("{head}{after}"), gate);
    r.b.caret = head.len();
    r.auto_fn(|_| None);
    r.sync();
    r.settle(100);
    r.no_auto();
    r.type_str(&last.to_string());
    r.wait();
    assert!(!r.open.is_empty(), "{}: a request goes out; sent {:?}", s(&c["name"]), r.sent);
    r.answer(Some(answer_of(c)), None);
    assert!(r.s.grey().is_some(), "{}: the grey shows before the key; sent {:?}; open {:?}", s(&c["name"]), r.sent, r.open);
    r
}

fn key_of(name: &str) -> Key {
    if name == "right" { Key::Right } else { Key::Tab }
}

fn grey_of(v: &Value) -> Option<Grey> {
    if v.is_null() { None } else { Some(Grey::new(s(&v["word"]), s(&v["next"]))) }
}

#[test]
fn the_cases_of_the_table() {
    let mut n = 0;
    for c in cases() {
        let name = s(&c["name"]).to_string();
        let mut r = rig_of(&c);
        let (before, after) = (s(&c["before"]).to_string(), s(&c["after"]).to_string());
        let taken = r.key(key_of(s(&c["key"])));
        let insert = s(&c["insert"]);
        assert_eq!(taken, !insert.is_empty(), "{name}: the key was taken");
        assert_eq!(r.b.text, format!("{before}{insert}{after}"), "{name}: the text after the key");
        assert_eq!(r.b.text.len() - r.b.caret, after.len(), "{name}: the caret stays before the text after it");
        assert_eq!(r.s.grey().cloned(), grey_of(&c["grey"]), "{name}: what shows after the key");
        n += 1;
        for t in c["then"].as_array().into_iter().flatten() {
            let mut r = rig_of(&c);
            r.key(key_of(s(&c["key"])));
            if let Some(typed) = t["type"].as_str() {
                r.type_str(typed);
            } else if let Some(pasted) = t["paste"].as_str() {
                r.b.type_str(pasted);
                r.sync();
            } else if t["back"].as_bool() == Some(true) {
                r.back();
            } else {
                r.key(key_of(s(&t["key"])));
            }
            r.settle(100);
            let want = s(&t["before"]);
            assert_eq!(&r.b.text[..r.b.caret], want, "{name}: {t}: the text before the caret");
            assert_eq!(&r.b.text[r.b.caret..], after, "{name}: {t}: the text after the caret");
            if let Some(saved) = t["saved"].as_u64() {
                assert_eq!(r.tally.saved + r.tally.mid_saved, saved, "{name}: {t}: keystrokes saved");
            }
            n += 1;
        }
    }
    println!("{n} cases");
    assert!(n >= 100);
}

#[test]
fn a_space_taken_back_is_not_a_character_put_in_and_one_that_stays_is() {
    let c: Value = serde_json::json!({"name": "counts", "before": "Please let me know if you have any ques", "after": "", "answer": {"word": "tions", "next": " about"}});
    let mut r = rig_of(&c);
    r.key(Key::Tab);
    assert_eq!((r.tally.taken, r.tally.saved), (1, 4), "orld: five letters minus the key; the space is counted once it has stayed");
    r.type_str(",");
    r.settle(100);
    assert_eq!(r.tally.saved, 4, "taken back: not counted");
    let mut r = rig_of(&c);
    r.key(Key::Tab);
    r.type_str("x");
    r.settle(100);
    assert_eq!(r.tally.saved, 5, "stayed: counted");
}

#[test]
fn a_replacement_that_fails_leaves_the_space_and_counts_it() {
    let c: Value = serde_json::json!({"name": "fails", "before": "Please let me know if you have any ques", "after": "", "answer": {"word": "tions", "next": ""}});
    let mut r = rig_of(&c);
    r.key(Key::Tab);
    r.b.replace_fails = true;
    r.type_str(",");
    r.settle(100);
    assert_eq!(r.b.text, "Please let me know if you have any questions ,");
    assert_eq!(r.tally.saved, 5);
}

#[test]
fn another_box_or_a_blur_settles_the_space() {
    let c: Value = serde_json::json!({"name": "blur", "before": "Please let me know if you have any ques", "after": "", "answer": {"word": "tions", "next": ""}});
    let mut r = rig_of(&c);
    r.key(Key::Tab);
    r.reset();
    assert_eq!(r.tally.saved, 5);
}

#[test]
fn a_box_that_took_the_space_back_itself_is_read_as_the_space_gone() {
    // (The Linux input method sees the key first: it commits the character in place of the space, and the box is then read.)
    let c: Value = serde_json::json!({"name": "box", "before": "Please let me know if you have any ques", "after": "", "answer": {"word": "tions", "next": ""}});
    let mut r = rig_of(&c);
    r.key(Key::Tab);
    assert_eq!(r.s.take_back_chars(), ".,;:!?)]}…%'’-");
    r.b.back();
    r.b.type_str(",");
    r.sync();
    r.settle(100);
    assert_eq!(r.b.text, "Please let me know if you have any questions,");
    assert_eq!(r.tally.saved, 4, "the space was taken back: not counted");
    assert!(r.log.iter().all(|e| !matches!(e, grayling_typing::Effect::Replace { .. })), "nothing was asked of the box");
    assert_eq!(r.s.take_back_chars(), "", "and nothing is left to take back");
    // A letter instead stays: the space is counted, and no character takes it back any more.
    let mut r = rig_of(&c);
    r.key(Key::Tab);
    r.type_str("x");
    r.settle(100);
    assert_eq!(r.s.take_back_chars(), "");
    // French keeps the space before ; : ! ?
    let c: Value = serde_json::json!({"name": "fr", "before": "Please let me know if you have any ques", "after": "", "answer": {"word": "tions", "next": "", "lang": "fra_Latn"}});
    let mut r = rig_of(&c);
    r.key(Key::Tab);
    assert_eq!(r.s.take_back_chars(), ".,)]}…%'’-");
}

#[test]
fn a_box_slow_to_show_the_insertion_still_has_its_space_taken_back() {
    use grayling_typing::logic::{Field, Place};
    use grayling_typing::{Effect, Suggester};
    let mut s = Suggester::new(Place::Other, "slow");
    s.set_gate(Gate { space_after: true, ..all() });
    let stale = Field::new("Please let me know if you have any ques", "");
    s.sync(0, Some(stale.clone()));
    let fx = s.tick(100, Some(stale.clone()));
    let id = fx.iter().find_map(|e| if let Effect::Ask { request_id, .. } = e { Some(*request_id) } else { None }).unwrap();
    s.answered(110, id, Some(ans().w("tions").n("")), Some(stale.clone()));
    let (taken, fx) = s.key(120, Key::Tab, Some(stale.clone()));
    assert!(taken && fx.iter().any(|e| matches!(e, Effect::Insert(t) if t == "tions ")));
    // The program reads the box as it was: the insertion is not in it yet.
    s.applied(121, Some(stale.clone()));
    assert_eq!(s.take_back_chars(), "", "not yet");
    // Then it shows it (the space is there), and a comma typed next takes it back.
    let now = Field::new("Please let me know if you have any questions ", "");
    s.sync(200, Some(now));
    assert!(!s.take_back_chars().is_empty(), "the space may be taken back now");
    let fx = s.sync(300, Some(Field::new("Please let me know if you have any questions ,", "")));
    assert!(fx.iter().any(|e| matches!(e, Effect::Replace { word, .. } if word == ",")), "{fx:?}");
}
