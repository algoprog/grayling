//! The text shown around the box (`BoxState::around`, docs/learning.md), through the loop: what the models are given as the text a typed text
//! answers, what the bag keeps with a sentence, and what the provider writes for a learning run; with the setting `text_around` on and off.

use grayling_app::fake::Rig;
use grayling_app::link::TextsEvent;
use grayling_app::system::App;
use serde_json::{Value, json};
use std::path::Path;
use tempfile::TempDir;

fn rig() -> (Rig, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let r = Rig::new(dir.path());
    r.link.quiet();
    (r, dir)
}

fn editor() -> App {
    App::bundle("com.apple.TextEdit", "TextEdit")
}

/// A message of `n` words, `m0 m1 m2 …`.
fn message(n: usize) -> String {
    (0..n).map(|i| format!("m{i}")).collect::<Vec<_>>().join(" ")
}

/// A number in letters (no digits: four in a row would be dropped).
fn letters(mut i: usize) -> String {
    let mut s = String::new();
    loop {
        s.push((b'a' + (i % 26) as u8) as char);
        i /= 26;
        if i == 0 {
            return s;
        }
    }
}

fn leave(r: &mut Rig) {
    r.sys.focus(editor(), 99, "");
    r.advance(50);
}

fn entries(r: &Rig) -> Vec<(String, Option<String>)> {
    let mut v: Vec<_> = r.bag.lock().unwrap().list().unwrap().entries.into_iter().map(|e| (e.text, e.around)).collect();
    v.sort();
    v
}

fn lines_of(dir: &Path, r: &mut Rig) -> Vec<Value> {
    let file = dir.join("texts.jsonl");
    std::fs::write(&file, b"").unwrap();
    r.link.texts(TextsEvent {
        reference: "run".into(),
        file: file.display().to_string(),
        since: 0,
        until: 1_800_000_000_000,
        fresh_since: 0,
    });
    r.pump();
    std::fs::read_to_string(&file).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

#[test]
fn the_setting_is_on_by_default_and_the_text_around_goes_with_the_request_as_its_reply() {
    let (mut r, _d) = rig();
    assert!(r.looper.settings().text_around);
    r.sys.focus(editor(), 1, "");
    r.sys.set_around(Some(&message(130)));
    r.advance(20);
    r.type_str("Hello wor", 20);
    r.advance(100);
    let (_, _, request, _) = r.link.last_ask().expect("a request");
    // The last 100 words (the host's `context_words`), whatever the surface the box is on (the desktop app asks for plain text).
    let want = (30..130).map(|i| format!("m{i}")).collect::<Vec<_>>().join(" ");
    assert_eq!(request.reply.as_deref(), Some(want.as_str()));
    assert_eq!(request.text, "Hello wor");
    assert!(request.prev.is_none() && request.doc.is_none());
    // A shorter text is sent whole, trimmed.
    r.sys.set_around(Some("  Are you free on Friday?\n"));
    r.type_str("e", 20);
    r.advance(100);
    assert_eq!(r.link.last_ask().unwrap().2.reply.as_deref(), Some("Are you free on Friday?"));
    // None, or nothing but white space: no reply.
    for around in [None, Some(" \n\t ")] {
        r.sys.set_around(around);
        r.type_str("e", 20);
        r.advance(100);
        assert_eq!(r.link.last_ask().unwrap().2.reply, None, "{around:?}");
    }
}

#[test]
fn off_nothing_is_sent_and_nothing_is_kept() {
    let (mut r, _d) = rig();
    r.change_settings(json!({ "text_around": false }));
    assert!(!r.looper.settings().text_around);
    r.sys.focus(editor(), 1, "");
    r.sys.set_around(Some("Are you free on Friday?"));
    r.advance(20);
    r.type_str("Yes I am free on Friday afternoon.", 20);
    r.advance(100);
    assert!(!r.link.asks().is_empty());
    assert!(r.link.asks().iter().all(|(_, _, req, _)| req.reply.is_none()), "no request carries it");
    leave(&mut r);
    assert_eq!(entries(&r), [("Yes I am free on Friday afternoon.".to_string(), None)]);
    // On again: both.
    r.change_settings(json!({ "text_around": true }));
    r.sys.focus(editor(), 2, "");
    r.sys.set_around(Some("Where shall we meet?"));
    r.advance(20);
    r.type_str("We could meet at the old cafe.", 20);
    r.advance(100);
    assert_eq!(r.link.last_ask().unwrap().2.reply.as_deref(), Some("Where shall we meet?"));
    leave(&mut r);
    assert_eq!(
        entries(&r),
        [
            ("We could meet at the old cafe.".to_string(), Some("Where shall we meet?".to_string())),
            ("Yes I am free on Friday afternoon.".to_string(), None),
        ]
    );
}

#[test]
fn a_sentence_is_kept_with_the_text_that_was_around_its_box_when_it_ended() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.sys.set_around(Some("Thanks for the update. Are you free on Friday?"));
    r.advance(20);
    r.type_str("I am free all day on Friday. ", 20);
    // A message came in meanwhile: what the next sentence answers.
    r.sys.set_around(Some("Great, see you then. What time suits you?"));
    r.type_str("Ten in the morning would suit me.", 20);
    leave(&mut r);
    let got = entries(&r);
    assert_eq!(got.len(), 2);
    // (The stretch ended with the focus: both sentences are kept with what stood around the box then.)
    for (_, around) in &got {
        assert_eq!(around.as_deref(), Some("Great, see you then. What time suits you?"));
    }
}

#[test]
fn what_is_kept_of_the_text_around_is_cut_and_cleaned() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    let around = format!("{} Call me on 5551234 or write to me@x.org. Are you free on Friday? See https://x.org/a.", message(130));
    r.sys.set_around(Some(&around));
    r.advance(20);
    r.type_str("Yes I am free on Friday.", 20);
    leave(&mut r);
    let got = entries(&r);
    assert_eq!(got.len(), 1);
    let kept = got[0].1.clone().unwrap();
    assert!(!kept.contains("5551234") && !kept.contains('@') && !kept.contains("https"), "{kept}");
    assert!(kept.ends_with("Are you free on Friday?"), "{kept}");
    // The cut came first: at most the last 100 words of what was shown.
    assert!(kept.split_whitespace().count() <= 100, "{}", kept.split_whitespace().count());
    assert!(!kept.contains("m0 "), "{kept}");
}

#[test]
fn nothing_of_the_text_around_is_kept_from_a_box_that_is_not_kept_from() {
    let (mut r, _d) = rig();
    let say = "Yes I am free on Friday afternoon.";
    // A password box.
    r.sys.focus(editor(), 1, "");
    r.sys.set_secure(true);
    r.sys.set_around(Some("What is your password for the account?"));
    r.advance(20);
    r.type_str(say, 20);
    leave(&mut r);
    // A private window.
    r.sys.focus(App::bundle("org.mozilla.firefox", "Firefox"), 2, "");
    r.sys.set_title("Mozilla Firefox Private Browsing");
    r.sys.set_around(Some("Where were you last night?"));
    r.advance(20);
    r.type_str(say, 20);
    leave(&mut r);
    // Learning off.
    r.change_settings(json!({ "learn": false }));
    r.sys.focus(editor(), 3, "");
    r.sys.set_around(Some("Where were you last night?"));
    r.advance(20);
    r.type_str(say, 20);
    leave(&mut r);
    assert!(entries(&r).is_empty());
    // Text that was pasted is not kept, and so neither is what it answered.
    r.change_settings(json!({ "learn": true }));
    r.sys.focus(editor(), 4, "");
    r.sys.set_around(Some("Where were you last night?"));
    r.advance(20);
    r.sys.paste("This sentence was pasted from somewhere else.");
    r.advance(50);
    leave(&mut r);
    assert!(entries(&r).is_empty());
}

#[test]
fn turning_the_setting_off_drops_what_waits_with_it_and_what_is_followed() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.sys.set_around(Some("Are you free on Friday?"));
    r.advance(20);
    r.type_str("Yes I am free on Friday afternoon. ", 20);
    leave(&mut r);
    assert_eq!(entries(&r).len(), 1);
    assert_eq!(r.bag.lock().unwrap().waiting_contexts(), 1);
    // Followed, not finished: the person turns it off.
    r.sys.focus(editor(), 2, "");
    r.sys.set_around(Some("Where shall we meet?"));
    r.advance(20);
    r.type_str("We could meet at the old cafe.", 20);
    r.change_settings(json!({ "text_around": false }));
    assert_eq!(r.bag.lock().unwrap().waiting_contexts(), 0);
    assert_eq!(entries(&r).iter().filter(|e| e.1.is_some()).count(), 0, "what waited keeps none");
    leave(&mut r);
    assert_eq!(entries(&r).len(), 2);
    assert!(entries(&r).iter().all(|e| e.1.is_none()));
}

#[test]
fn many_sentences_that_answer_the_same_text_keep_it_once() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.sys.set_around(Some("Can you tell me about your week?"));
    r.advance(20);
    r.type_str("It was a quiet week for me. I read two long books. Then I went walking in the hills.", 10);
    leave(&mut r);
    assert_eq!(entries(&r).len(), 3);
    assert_eq!(r.bag.lock().unwrap().waiting_contexts(), 1);
}

#[test]
fn the_provider_writes_the_sentences_that_answered_something_as_user_lines_with_their_reply() {
    let (mut r, d) = rig();
    r.sys.focus(editor(), 1, "");
    r.sys.set_around(Some("Are you free on Friday?"));
    r.advance(20);
    r.type_str("Yes I am free on Friday afternoon.", 20);
    leave(&mut r);
    r.sys.focus(editor(), 2, "");
    r.advance(20);
    r.type_str("This one answered nothing at all.", 20);
    leave(&mut r);
    let lines = lines_of(d.path(), &mut r);
    assert_eq!(lines.len(), 2);
    let with = lines.iter().find(|l| l["text"] == "Yes I am free on Friday afternoon.").unwrap();
    assert_eq!(with["kind"], "user");
    assert_eq!(with["reply"], "Are you free on Friday?");
    assert_eq!(with["ts"], 1_800_000_000_000u64);
    let without = lines.iter().find(|l| l["text"] == "This one answered nothing at all.").unwrap();
    assert_eq!(without["kind"], "doc");
    assert!(without.get("reply").is_none());
    let reply = r.link.texts_replies().pop().unwrap();
    assert_eq!((reply.user, reply.doc, reply.agent, reply.fresh), (1, 1, 0, 2));
    // With the setting off nothing of what was kept goes with a `reply`.
    r.change_settings(json!({ "text_around": false }));
    let lines = lines_of(d.path(), &mut r);
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|l| l["kind"] == "doc" && l.get("reply").is_none()));
    let reply = r.link.texts_replies().pop().unwrap();
    assert_eq!((reply.user, reply.doc), (0, 2));
}

fn all_files(dir: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(all_files(&p));
        } else {
            out.push((p.clone(), std::fs::read(&p).unwrap_or_default()));
        }
    }
    out
}

#[test]
fn the_text_around_is_only_ever_in_the_encrypted_bag_and_goes_with_its_sentence_when_that_is_deleted() {
    let (mut r, d) = rig();
    let secret = "zorkmidplover";
    for i in 0..45 {
        r.sys.focus(editor(), 100 + i, "");
        r.sys.set_around(Some(&format!("Tell me about {secret} number {}.", letters(i as usize))));
        r.advance(20);
        r.type_str(&format!("I know nothing of {} at all.", letters(i as usize)), 5);
        leave(&mut r);
    }
    let files = all_files(d.path());
    assert!(files.iter().any(|(p, _)| p.extension().is_some_and(|e| e == "bag")), "bags were written");
    for (p, b) in &files {
        assert!(!String::from_utf8_lossy(b).contains(secret), "{}", p.display());
    }
    // What is listed has both, and the debug text of the bag says counts only.
    let all = entries(&r);
    assert_eq!(all.len(), 45);
    assert!(all.iter().all(|(_, a)| a.as_deref().is_some_and(|a| a.contains(secret))));
    assert!(!format!("{:?}", r.bag.lock().unwrap()).contains(secret));
    // One sentence deleted (what is in a bag file, and what waits): the text goes with it.
    let (written, waiting) = {
        let l = r.bag.lock().unwrap().list().unwrap();
        (l.entries.iter().find(|e| e.at.bag.is_some()).unwrap().at, l.entries.iter().find(|e| e.at.bag.is_none()).map(|e| e.at))
    };
    let mut bag = r.bag.lock().unwrap();
    let before: Vec<_> = bag.list().unwrap().entries.iter().map(|e| (e.text.clone(), e.around.clone())).collect();
    assert!(bag.delete_sentence(written).unwrap());
    let after: Vec<_> = bag.list().unwrap().entries.iter().map(|e| (e.text.clone(), e.around.clone())).collect();
    assert_eq!(after.len(), before.len() - 1);
    let gone: Vec<_> = before.iter().filter(|b| !after.contains(b)).collect();
    assert_eq!(gone.len(), 1);
    let (text, around) = gone[0].clone();
    assert!(around.is_some());
    assert!(!after.iter().any(|(t, a)| *t == text || *a == around), "neither the sentence nor the text it answered is left");
    if let Some(w) = waiting {
        assert!(bag.delete_sentence(w).unwrap());
    }
    drop(bag);
    // Everything deleted: nothing of it in any file, the key included.
    r.bag.lock().unwrap().delete_all().unwrap();
    assert!(all_files(&d.path().join("bag")).is_empty());
}
