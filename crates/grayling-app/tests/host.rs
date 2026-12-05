//! The real link against a real engine host (in this process, with a fake brain): it connects, asks, sends counts, and connects again
//! after the host died, without losing what waited for it.
#![cfg(unix)]

use grayling_app::link::{
    AskOptions, CorrectAsk, CorrectMode, CorrectReply, HostLink, Link, LinkEvent, LinkSink, NoAnswer, NoCorrection, Reply,
};
use grayling_host::service::Timings;
use grayling_host::testing::{Fakes, TestHost};
use grayling_protocol::client::{Client, Options};
use grayling_protocol::paths::Paths;
use grayling_typing::types::{Counts, Request, State};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WITHIN: Duration = Duration::from_secs(15);

fn timings() -> Timings {
    Timings { idle_exit: Duration::from_secs(3600), ..Timings::default() }
}

fn opts(paths: &Paths) -> Options {
    let mut o = Options::new("desktop", "0.1.0");
    o.paths = Some(paths.clone());
    o.engine = "0.1.0".into();
    o.start_timeout = Duration::from_secs(2);
    o
}

fn wait_for<T>(rx: &Receiver<LinkEvent>, mut f: impl FnMut(&LinkEvent) -> Option<T>) -> T {
    let end = Instant::now() + WITHIN;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(e) => {
                if let Some(v) = f(&e) {
                    return v;
                }
            }
            Err(_) => panic!("the event did not come"),
        }
    }
}

fn start_link(paths: &Paths) -> (HostLink, Receiver<LinkEvent>) {
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let sink: LinkSink = Arc::new(move |e| drop(tx.lock().unwrap().send(e)));
    let mut link = HostLink::new(opts(paths));
    link.start(sink);
    (link, rx)
}

/// Asks until the host has loaded and answers (one that has just started says `starting`).
fn ask_until_answered(link: &mut HostLink, rx: &Receiver<LinkEvent>, first_id: u64, text: &str) -> String {
    let o = AskOptions { precision: 0.2, next_word: true, fix_typos: true, partial: false };
    for id in first_id..first_id + 150 {
        link.ask(id, 1, &Request { text: text.into(), ..Request::default() }, &o);
        let reply = wait_for(rx, |e| match e {
            LinkEvent::Answer { id: i, reply } if *i == id => Some(reply.clone()),
            _ => None,
        });
        if let Reply::Answer(a) = reply {
            return a.word;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("never answered");
}

fn shown_total(paths: &Paths) -> u64 {
    let c = Client::connect(&opts(paths), |_| {}).unwrap();
    c.state().unwrap().status.usage.total.shown
}

fn until(mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + WITHIN;
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn connects_asks_counts_and_connects_again_after_the_host_died() {
    let home = tempfile::tempdir().unwrap();
    let fakes = Fakes::new();
    let mut host = TestHost::start(home.path(), "0.1.0", timings(), fakes.parts()).unwrap();
    let paths = host.paths.clone();
    let (mut link, rx) = start_link(&paths);
    wait_for(&rx, |e| matches!(e, LinkEvent::Host(true)).then_some(()));
    wait_for(&rx, |e| matches!(e, LinkEvent::State(_)).then_some(()));
    link.warm();
    wait_for(&rx, |e| matches!(e, LinkEvent::State(State::Ready)).then_some(()));
    // A request: the answer comes with its id.
    let o = AskOptions { precision: 0.2, next_word: true, fix_typos: true, partial: false };
    assert_eq!(ask_until_answered(&mut link, &rx, 100, "Hello w"), "ans:Hello w");
    // Counts and kept words reach the host.
    link.count(Counts { shown: 3, ..Counts::default() });
    link.keep("teh");
    assert!(until(|| shown_total(&paths) == 3));
    // The host dies.
    link.count(Counts { shown: 2, ..Counts::default() });
    host.stop();
    wait_for(&rx, |e| matches!(e, LinkEvent::Host(false)).then_some(()));
    // What happens while it is gone is kept, and a request gets no answer rather than none at all.
    link.count(Counts { shown: 4, ..Counts::default() });
    link.keep("wrod");
    link.ask(8, 1, &Request { text: "x".into(), ..Request::default() }, &o);
    let reply = wait_for(&rx, |e| match e {
        LinkEvent::Answer { id: 8, reply } => Some(reply.clone()),
        _ => None,
    });
    assert_eq!(reply, Reply::None(NoAnswer::Failed));
    link.provide(true, 1_800_000_000_000);
    // A host comes back (another one: the old one is gone), and the link finds it.
    let mut host2 = TestHost::start(home.path(), "0.1.0", timings(), fakes.parts()).unwrap();
    wait_for(&rx, |e| matches!(e, LinkEvent::Host(true)).then_some(()));
    assert!(until(|| shown_total(&paths) >= 3 + 4), "what waited was sent");
    link.warm();
    assert_eq!(ask_until_answered(&mut link, &rx, 200, "Hello again"), "ans:Hello again");
    link.stop();
    host2.stop();
}

#[test]
fn no_host_and_no_program_to_start_one_is_a_link_that_keeps_trying() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::for_home(home.path()).unwrap();
    let (mut link, rx) = start_link(&paths);
    // Nothing connects, and nothing is said; asking is answered with no answer, and the loop is never blocked.
    let t = Instant::now();
    link.ask(1, 1, &Request::default(), &AskOptions { precision: 0.2, next_word: true, fix_typos: true, partial: false });
    link.count(Counts { shown: 1, ..Counts::default() });
    assert!(t.elapsed() < Duration::from_millis(200));
    let reply = wait_for(&rx, |e| match e {
        LinkEvent::Answer { id: 1, reply } => Some(reply.clone()),
        _ => None,
    });
    assert_eq!(reply, Reply::None(NoAnswer::Failed));
    link.stop();
}

#[test]
fn a_sentence_is_corrected_through_the_real_link_and_a_host_without_the_model_says_so() {
    let home = tempfile::tempdir().unwrap();
    let fakes = Fakes::new();
    let mut host = TestHost::start(home.path(), "0.1.0", timings(), fakes.parts()).unwrap();
    let (mut link, rx) = start_link(&host.paths.clone());
    wait_for(&rx, |e| matches!(e, LinkEvent::Host(true)).then_some(()));
    link.warm();
    wait_for(&rx, |e| matches!(e, LinkEvent::State(State::Ready)).then_some(()));
    let ask = CorrectAsk { text: "i will definately recieve teh message.".into(), mode: CorrectMode::Fix, ..CorrectAsk::default() };
    let mut got = None;
    for id in 1..150u64 {
        link.correct(id, 1, &ask);
        let reply = wait_for(&rx, |e| match e {
            LinkEvent::Corrected { id: i, reply } if *i == id => Some(reply.clone()),
            _ => None,
        });
        if let CorrectReply::Correction(c) = reply {
            got = Some(c);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let c = got.expect("a correction");
    assert_eq!(c.text, "I will definitely receive the message.");
    assert!(!c.edits.is_empty());
    // Edits are for the text that was sent, in characters.
    assert_eq!(grayling_protocol::messages::apply_edits(&ask.text, &c.edits), c.text);
    // Nothing to fix is a reason, not a correction.
    link.correct(500, 1, &CorrectAsk { text: "The cat sat on the mat.".into(), ..CorrectAsk::default() });
    let reply = wait_for(&rx, |e| match e {
        LinkEvent::Corrected { id: 500, reply } => Some(reply.clone()),
        _ => None,
    });
    assert_eq!(reply, CorrectReply::None(NoCorrection::NothingToFix));
    // Without a host: a failure at once, never a wait.
    host.stop();
    wait_for(&rx, |e| matches!(e, LinkEvent::Host(false)).then_some(()));
    link.correct(600, 1, &ask);
    let reply = wait_for(&rx, |e| match e {
        LinkEvent::Corrected { id: 600, reply } => Some(reply.clone()),
        _ => None,
    });
    assert_eq!(reply, CorrectReply::None(NoCorrection::Failed));
    link.stop();
}
