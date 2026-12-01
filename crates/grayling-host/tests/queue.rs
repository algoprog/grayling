//! The queue and the engine's thread, through the socket: the newest request of a tab, cancelling, the 2 s and 10 s limits,
//! `elsewhere`, a client that goes away, the idle unload, reloading, the engine that panics.
#![cfg(unix)]

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use grayling_host::seams::Personal;
use grayling_host::testing::Fakes;
use grayling_protocol::messages::*;
use serde_json::json;

const SECS: Duration = Duration::from_secs(5);

fn none(r: Suggestion) -> String {
    match r {
        Suggestion::None(w) => w,
        Suggestion::Answer(a) => panic!("an answer: {}", a.word),
    }
}

fn word(r: Suggestion) -> String {
    match r {
        Suggestion::Answer(a) => a.word,
        Suggestion::None(w) => panic!("none: {w}"),
    }
}

#[test]
fn the_newest_request_of_a_tab_drops_the_one_before_whether_it_waits_or_runs() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|_| Duration::from_millis(400));
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let (_, one) = c.suggest_async(&req_tab("one", "tab-a")).unwrap();
    // The first is decoding when the others come.
    assert!(fakes.script.wait_for("suggest:one", SECS).is_some());
    let (_, two) = c.suggest_async(&req_tab("two", "tab-a")).unwrap();
    let (_, other) = c.suggest_async(&req_tab("other", "tab-b")).unwrap();
    let (_, three) = c.suggest_async(&req_tab("three", "tab-a")).unwrap();
    assert_eq!(none(one.recv().unwrap().unwrap()), "dropped");
    assert_eq!(none(two.recv().unwrap().unwrap()), "dropped");
    // Another tab's request stays, and so does the newest.
    assert_eq!(word(other.recv().unwrap().unwrap()), "ans:other");
    assert_eq!(word(three.recv().unwrap().unwrap()), "ans:three");
    let log = fakes.script.log();
    assert!(log.contains(&"cancelled:one".to_string()), "{log:?}");
    assert!(!log.iter().any(|l| l == "suggest:two"), "the waiting one never ran: {log:?}");
    // Order: one at a time, in order.
    let started: Vec<_> = log.iter().filter(|l| l.starts_with("suggest:")).cloned().collect();
    assert_eq!(started, ["suggest:one", "suggest:other", "suggest:three"]);
}

#[test]
fn requests_without_a_tab_are_never_dropped_for_a_newer_one() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|_| Duration::from_millis(60));
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let rs: Vec<_> = (0..4).map(|i| c.suggest_async(&req(&format!("r{i}"))).unwrap().1).collect();
    for (i, r) in rs.into_iter().enumerate() {
        assert_eq!(word(r.recv().unwrap().unwrap()), format!("ans:r{i}"));
    }
}

#[test]
fn a_cancel_stops_the_decode() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|_| Duration::from_secs(30));
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let (id, r) = c.suggest_async(&req("long")).unwrap();
    assert!(fakes.script.wait_for("suggest:long", SECS).is_some());
    let t0 = Instant::now();
    c.cancel(id).unwrap();
    assert_eq!(none(r.recv_timeout(Duration::from_secs(3)).unwrap().unwrap()), "dropped");
    assert!(t0.elapsed() < Duration::from_secs(1));
    assert!(fakes.script.wait_for("cancelled:long", SECS).is_some());
    // Cancelling what is not there, or is done, is fine.
    c.cancel(9999).unwrap();
    // The engine is free for the next one.
    fakes.script.set_delay(|_| Duration::from_millis(1));
    assert_eq!(word(c.suggest(&req("next")).unwrap()), "ans:next");
}

#[test]
fn a_request_that_waited_over_the_limit_is_dropped_without_waiting_for_the_one_before() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|t| if t == "first" { Duration::from_millis(1500) } else { Duration::from_millis(1) });
    let mut t = quiet();
    t.worker.queue = Duration::from_millis(250);
    let host = start(h.path(), &fakes, t);
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let (_, first) = c.suggest_async(&req("first")).unwrap();
    assert!(fakes.script.wait_for("suggest:first", SECS).is_some());
    let t0 = Instant::now();
    let (_, second) = c.suggest_async(&req("second")).unwrap();
    assert_eq!(none(second.recv_timeout(Duration::from_secs(3)).unwrap().unwrap()), "dropped");
    let waited = t0.elapsed();
    assert!(waited >= Duration::from_millis(200) && waited < Duration::from_millis(900), "{waited:?}");
    assert_eq!(word(first.recv().unwrap().unwrap()), "ans:first");
    assert!(!fakes.script.log().iter().any(|l| l == "suggest:second"));
}

#[test]
fn a_decode_over_the_limit_is_cancelled() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|_| Duration::from_secs(30));
    let mut t = quiet();
    t.worker.decode = Duration::from_millis(300);
    let host = start(h.path(), &fakes, t);
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let t0 = Instant::now();
    assert_eq!(none(c.suggest(&req("forever")).unwrap()), "dropped");
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
    assert!(fakes.script.wait_for("cancelled:forever", SECS).is_some());
}

#[test]
fn elsewhere_is_for_the_desktop_app_only_and_only_for_the_same_text() {
    let h = home();
    let fakes = Fakes::new();
    let mut t = quiet();
    t.elsewhere = Duration::from_millis(700);
    let host = start(h.path(), &fakes, t);
    let hydor = client(&host.paths, "hydor");
    let desktop = client(&host.paths, "desktop");
    wait_loaded(&hydor, &host);
    let long = "Dear Anna, I hope you are well and that th";
    // Hydor asks; the desktop app asks about the same text a moment later: the box is Hydor's.
    assert_eq!(word(hydor.suggest(&req(long)).unwrap()), format!("ans:{long}"));
    assert_eq!(none(desktop.suggest(&req(long)).unwrap()), "elsewhere");
    // Only the last 40 characters have to be the same.
    assert_eq!(none(desktop.suggest(&req(&format!("Something else entirely. {long}"))).unwrap()), "elsewhere");
    // Another text is the desktop app's.
    assert!(matches!(desktop.suggest(&req("Quite another sentence that I typed")).unwrap(), Suggestion::Answer(_)));
    // A short text counts when it is the same one (the first letters of a box), and another short text does not.
    assert_eq!(word(hydor.suggest(&req("short")).unwrap()), "ans:short");
    assert_eq!(none(desktop.suggest(&req("short")).unwrap()), "elsewhere");
    assert!(matches!(desktop.suggest(&req("shirt")).unwrap(), Suggestion::Answer(_)));
    // The input method hears of the text a key or two behind the box (or ahead of it): the same box.
    assert_eq!(none(desktop.suggest(&req(&long[..long.len() - 2])).unwrap()), "elsewhere");
    assert_eq!(none(desktop.suggest(&req(&format!("{long}ab"))).unwrap()), "elsewhere");
    assert!(matches!(desktop.suggest(&req(&long[..long.len() - 9])).unwrap(), Suggestion::Answer(_)));
    // The same client never gets it, nor another that is not the desktop app.
    assert!(matches!(hydor.suggest(&req(long)).unwrap(), Suggestion::Answer(_)));
    let cli = client(&host.paths, "cli");
    assert!(matches!(cli.suggest(&req(long)).unwrap(), Suggestion::Answer(_)));
    // After the two seconds (here 0.7 s) it is the desktop app's again.
    std::thread::sleep(Duration::from_millis(900));
    assert!(matches!(desktop.suggest(&req(long)).unwrap(), Suggestion::Answer(_)));
}

#[test]
fn a_partial_text_is_elsewhere_when_it_is_the_end_of_another_clients_text() {
    let h = home();
    let fakes = Fakes::new();
    let mut t = quiet();
    t.elsewhere = Duration::from_millis(900);
    let host = start(h.path(), &fakes, t);
    let hydor = client(&host.paths, "hydor");
    let desktop = client(&host.paths, "desktop");
    wait_loaded(&hydor, &host);
    let long = "Dear Anna, I hope you are well and that th";
    assert_eq!(word(hydor.suggest(&req(long)).unwrap()), format!("ans:{long}"));
    let partial = |text: &str, tab: &str| SuggestRequest { partial: true, tab: Some(tab.into()), ..req(text) };
    // The input method knows only what was typed since the focus: the end of the page's text. The box is the page's.
    assert_eq!(none(desktop.suggest(&partial("I hope you are well and that th", "b1")).unwrap()), "elsewhere");
    // A letter or two ahead of the page, or behind it.
    assert_eq!(none(desktop.suggest(&partial("I hope you are well and that the", "b1")).unwrap()), "elsewhere");
    // Another text with the same box within a second: the box's.
    assert_eq!(none(desktop.suggest(&partial("a", "b1")).unwrap()), "elsewhere");
    // Another box (another tab) with text that is nobody's, or too few letters, or a text that is not the end of the page's: its own.
    assert!(matches!(desktop.suggest(&partial("Quite another sentence", "b2")).unwrap(), Suggestion::Answer(_)));
    assert!(matches!(desktop.suggest(&partial("th", "b3")).unwrap(), Suggestion::Answer(_)));
    assert!(matches!(desktop.suggest(&partial("Dear Anna, I hope", "b4")).unwrap(), Suggestion::Answer(_)));
    // A short end (under 8 characters) matches only when the text is partial; a text that is not is not matched by so little.
    assert_eq!(none(desktop.suggest(&partial("that th", "b5")).unwrap()), "elsewhere");
    assert!(matches!(desktop.suggest(&req("that th")).unwrap(), Suggestion::Answer(_)));
    // The box's own memory ends after a second.
    std::thread::sleep(Duration::from_millis(1100));
    assert!(matches!(desktop.suggest(&partial("zz zz", "b1")).unwrap(), Suggestion::Answer(_)));
}

#[test]
fn the_desktop_apps_request_waits_for_a_box_in_use_to_ask_about_the_same_text() {
    let h = home();
    let fakes = Fakes::new();
    let mut t = quiet();
    t.elsewhere_wait = Duration::from_millis(400);
    let host = start(h.path(), &fakes, t);
    let desktop = client(&host.paths, "desktop");
    wait_loaded(&desktop, &host);
    let hydor = client(&host.paths, "hydor");
    let text = "Dear Anna, I hope you are well";
    // No box of another client is in use: the desktop app's request is answered at once.
    let t0 = Instant::now();
    assert!(matches!(desktop.suggest(&req(text)).unwrap(), Suggestion::Answer(_)));
    assert!(t0.elapsed() < Duration::from_millis(300), "{:?}", t0.elapsed());
    // A box is in use (it got the focus): the input method asks at the key, the page's box 60 ms later (its pause): the box is the page's.
    hydor.warm().unwrap();
    let text = "Dear Anna, I hope you are well and";
    let (got, asked) = std::thread::scope(|s| {
        let d = s.spawn(|| desktop.suggest(&req(text)).unwrap());
        std::thread::sleep(Duration::from_millis(60));
        let h = hydor.suggest(&req(text)).unwrap();
        (d.join().unwrap(), h)
    });
    assert_eq!(none(got), "elsewhere");
    assert_eq!(word(asked), format!("ans:{text}"));
    // Nobody asks about it: the wait ends and the desktop app is answered, late by the wait.
    let t0 = Instant::now();
    assert!(matches!(desktop.suggest(&req("A text that no page asked about")).unwrap(), Suggestion::Answer(_)));
    assert!(t0.elapsed() >= Duration::from_millis(350), "{:?}", t0.elapsed());
}

#[test]
fn a_client_that_goes_away_mid_request_costs_nothing() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|t| if t == "doomed" { Duration::from_secs(30) } else { Duration::from_millis(1) });
    let host = start(h.path(), &fakes, quiet());
    let stayer = client(&host.paths, "stayer");
    wait_loaded(&stayer, &host);
    {
        let leaver = client(&host.paths, "leaver");
        let _ = leaver.suggest_async(&req("doomed")).unwrap();
        assert!(fakes.script.wait_for("suggest:doomed", SECS).is_some());
    }
    // The decode is stopped for nobody, and the next request is answered.
    assert!(fakes.script.wait_for("cancelled:doomed", SECS).is_some());
    assert_eq!(word(stayer.suggest(&req("after")).unwrap()), "ans:after");
    let i = stayer.info().unwrap();
    assert_eq!(i.clients.len(), 1);
}

#[test]
fn sessions_have_names_of_their_clients_own() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "hydor");
    wait_loaded(&c, &host);
    c.session(&SessionFeed { session: "s1".into(), texts: vec!["a".into(), "b".into()], own: Some(vec![true, false]) }).unwrap();
    assert!(fakes.script.wait_for("session:hydor::s1:2", SECS).is_some(), "{:?}", fakes.script.log());
    let r = SuggestRequest { text: "hello".into(), session: Some("s1".into()), surface: Surface::Chat, ..Default::default() };
    c.suggest(&r).unwrap();
    assert_eq!(fakes.script.last_session.lock().unwrap().as_deref(), Some("hydor::s1"));
}

#[test]
fn a_fix_that_is_not_whole_or_was_kept_is_left_out() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let fix = |typed: &str, word: &str, conf: f64| Some(FixAnswer { back: 3, typed: typed.into(), word: word.into(), conf, open: false });
    let get = |f: Option<FixAnswer>| {
        *fakes.script.fix.lock().unwrap() = f;
        match c.suggest(&req("x")).unwrap() {
            Suggestion::Answer(a) => a.fix,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(get(fix("teh", "the", 0.9)).map(|f| f.word), Some("the".into()));
    assert!(get(fix("same", "same", 0.9)).is_none());
    assert!(get(fix("", "the", 0.9)).is_none());
    assert!(get(fix("teh", "the", 1.5)).is_none());
    assert!(get(fix(&"x".repeat(65), "the", 0.5)).is_none());
    c.keep("teh").unwrap();
    assert!(get(fix("Teh", "the", 0.9)).is_none());
    c.request("kept.forget", serde_json::Value::Null).unwrap();
    assert!(get(fix("teh", "the", 0.9)).is_some());
}

#[test]
fn the_models_are_unloaded_after_the_idle_time_and_loaded_again_by_the_next_request() {
    let h = home();
    let fakes = Fakes::new();
    let mut t = quiet();
    t.worker.idle = Duration::from_millis(400);
    let host = start(h.path(), &fakes, t);
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    assert_eq!(word(c.suggest(&req("a")).unwrap()), "ans:a");
    assert!(fakes.script.wait_for("unload", SECS).is_some());
    assert!(until(SECS, || (!host.service.is_loaded()).then_some(())).is_some());
    let st = c.state().unwrap().status;
    assert_eq!(st.state, State::Ready);
    assert!(st.detail.unwrap().contains("Starts when you type"));
    // Asked again, it says it is starting, and then it answers.
    assert_eq!(none(c.suggest(&req("b")).unwrap()), "starting");
    assert!(until(SECS, || host.service.is_loaded().then_some(())).is_some());
    assert_eq!(fakes.script.count("load"), 2);
    assert_eq!(word(c.suggest(&req("c")).unwrap()), "ans:c");
    // Typing keeps it loaded.
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(word(c.suggest(&req("keep")).unwrap()), "ans:keep");
    }
    assert_eq!(fakes.script.count("load"), 2);
}

#[test]
fn a_new_personal_model_or_other_threads_load_again() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    assert_eq!(fakes.script.count("load"), 1);
    // A personal model appears: the next request has the engine load it, and is answered by the old one meanwhile.
    *fakes.setup.personal.lock().unwrap() =
        Some(Personal { dir: h.path().join("personal"), trained_at: 1000, tokens: Some(5), languages: None });
    assert_eq!(word(c.suggest(&req("a")).unwrap()), "ans:a");
    assert!(until(SECS, || (fakes.script.count("load") == 2).then_some(())).is_some());
    let m = c.state().unwrap().status.model;
    assert_eq!((m.kind.as_str(), m.trained_at, m.tokens), ("personal", Some(1000), Some(5)));
    // The same model is not loaded again.
    c.suggest(&req("b")).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fakes.script.count("load"), 2);
    // Another number of threads: the engine is let go of, and loaded at the next request.
    c.set(json!({"threads": 3})).unwrap();
    assert!(fakes.script.wait_for("unload", SECS).is_some());
    assert_eq!(none(c.suggest(&req("c")).unwrap()), "starting");
    assert!(until(SECS, || (fakes.script.count("load") == 3).then_some(())).is_some());
}

#[test]
fn an_engine_that_panics_is_unloaded_and_loaded_again_and_gives_up_after_three() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    *fakes.script.panic_on.lock().unwrap() = Some("boom".into());
    assert_eq!(none(c.suggest(&req("boom")).unwrap()), "failed");
    assert!(until(SECS, || (!host.service.is_loaded()).then_some(())).is_some());
    // Asked again it loads again and answers.
    assert_eq!(none(c.suggest(&req("fine")).unwrap()), "starting");
    assert!(until(SECS, || host.service.is_loaded().then_some(())).is_some());
    assert_eq!(word(c.suggest(&req("fine")).unwrap()), "ans:fine");
    for _ in 0..2 {
        assert_eq!(none(c.suggest(&req("boom")).unwrap()), "failed");
        std::thread::sleep(Duration::from_millis(100));
        if !host.service.is_loaded() {
            c.suggest(&req("fine")).unwrap();
            assert!(until(SECS, || host.service.is_loaded().then_some(())).is_some() || c.state().unwrap().status.state == State::Failed);
        }
    }
    // Three in ten minutes: failed, with the reason; and nothing is tried before its wait is over.
    assert!(until(SECS, || (c.state().unwrap().status.state == State::Failed).then_some(())).is_some());
    let d = c.state().unwrap().status.detail.unwrap();
    assert!(d.contains("stopped unexpectedly"), "{d}");
    assert_eq!(none(c.suggest(&req("fine")).unwrap()), "failed");
}

#[test]
fn loading_shows_as_starting_and_a_failed_load_as_failed() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.load_ms.store(500, std::sync::atomic::Ordering::SeqCst);
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "starting");
    assert!(until(SECS, || (c.state().unwrap().status.state == State::Starting).then_some(())).is_some());
    assert_eq!(c.state().unwrap().status.detail.as_deref(), Some("Loading the language models"));
    assert!(until(SECS, || (c.state().unwrap().status.state == State::Ready && host.service.is_loaded()).then_some(())).is_some());
    drop(host);

    let h = home();
    let fakes = Fakes::new();
    fakes.script.fail_load.store(true, std::sync::atomic::Ordering::SeqCst);
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "starting");
    assert!(until(SECS, || (c.state().unwrap().status.state == State::Failed).then_some(())).is_some());
    let st = c.state().unwrap().status;
    assert!(st.detail.unwrap().contains("could not be loaded: the models are broken"));
    assert_eq!(none(c.suggest(&req("a")).unwrap()), "failed");
    let _ = Arc::new(0);
}

#[test]
fn a_word_list_that_is_published_and_missing_is_fetched_and_loaded_and_not_asked_for_again() {
    let h = home();
    let fakes = Fakes::new();
    fakes.setup.words_published.store(true, std::sync::atomic::Ordering::SeqCst);
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    // fetched once the engine is up, and the engine loads again with the list named in what it is given
    assert!(until(SECS, || (fakes.setup.words_prepares.load(std::sync::atomic::Ordering::SeqCst) == 1).then_some(())).is_some());
    assert_eq!(word(c.suggest(&req("a")).unwrap()), "ans:a");
    assert!(until(SECS, || (fakes.script.count("load") == 2).then_some(())).is_some());
    assert!(fakes.setup.words.lock().unwrap().is_some());
    // it is there now: not fetched again, not loaded again
    for t in ["b", "c"] {
        assert_eq!(word(c.suggest(&req(t)).unwrap()), format!("ans:{t}"));
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(fakes.setup.words_prepares.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(fakes.script.count("load"), 2);
}

#[test]
fn a_word_list_that_cannot_be_fetched_stops_nothing_and_is_not_asked_for_at_every_request() {
    let h = home();
    let fakes = Fakes::new();
    fakes.setup.words_published.store(true, std::sync::atomic::Ordering::SeqCst);
    *fakes.setup.prepare_error.lock().unwrap() = Some("offline".into()); // (the small model is there: only the list is asked for)
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    assert!(until(SECS, || (fakes.setup.words_prepares.load(std::sync::atomic::Ordering::SeqCst) >= 1).then_some(())).is_some());
    for t in ["a", "b", "c"] {
        assert_eq!(word(c.suggest(&req(t)).unwrap()), format!("ans:{t}"));
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(fakes.setup.words_prepares.load(std::sync::atomic::Ordering::SeqCst) <= 1);
    assert_eq!(fakes.script.count("load"), 1);
}
