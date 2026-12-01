//! The wire: hello, lines, answers, settings, the status and its throttle, claims, learning calls. Real Unix sockets in a
//! temporary GRAYLING_HOME, a host in this process with a fake brain.
#![cfg(unix)]

mod common;

use std::io::Write;
use std::time::{Duration, Instant};

use common::*;
use grayling_host::testing::Fakes;
use grayling_protocol::client::ClientError;
use grayling_protocol::messages::*;
use serde_json::{Value, json};

#[test]
fn hello_comes_first() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let mut c = Raw::connect(&host.paths);
    c.send_json(json!({"id": 5, "op": "state"}));
    let e = c.recv().unwrap();
    assert_eq!(e["error"]["code"], "hello");
    assert_eq!(e["id"], 5);
    assert!(c.closed(Duration::from_secs(2)));
}

#[test]
fn hello_answers_with_protocol_engine_and_pid() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let mut c = Raw::connect(&host.paths);
    let a = c.hello("myapp");
    assert_eq!((a["id"].clone(), a["protocol"].clone(), a["engine"].clone()), (json!(1), json!(1), json!("0.1.0")));
    assert_eq!(a["pid"], std::process::id());
    // A second hello is a bad request; the connection goes on.
    c.send_json(json!({"id": 2, "op": "hello", "protocol": 1, "client": "x"}));
    assert_eq!(c.recv().unwrap()["error"]["code"], "bad");
    c.send_json(json!({"id": "text-id", "op": "state"}));
    let s = c.recv().unwrap();
    assert_eq!(s["id"], "text-id");
    assert_eq!(s["status"]["state"], "ready");
}

#[test]
fn a_protocol_the_host_does_not_speak() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let mut c = Raw::connect(&host.paths);
    c.send_json(json!({"id": 1, "op": "hello", "protocol": 2, "client": "x"}));
    let e = c.recv().unwrap();
    assert_eq!(e["error"]["code"], "protocol");
    assert_eq!(e["protocols"], json!([1]));
    assert!(c.closed(Duration::from_secs(2)));
}

#[test]
fn client_names_are_checked() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    for name in ["", "has space", &"x".repeat(41), "sla/sh"] {
        let mut c = Raw::connect(&host.paths);
        c.send_json(json!({"id": 1, "op": "hello", "protocol": 1, "client": name}));
        assert_eq!(c.recv().unwrap()["error"]["code"], "bad", "{name:?}");
        assert!(c.closed(Duration::from_secs(2)));
    }
    let mut c = Raw::connect(&host.paths);
    assert!(c.hello("a.b_c-1").get("error").is_none());
}

#[test]
fn unknown_ops_and_fields() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let mut c = Raw::connect(&host.paths);
    c.hello("t");
    c.send_json(json!({"id": 9, "op": "frobnicate"}));
    let e = c.recv().unwrap();
    assert_eq!((e["id"].clone(), e["error"]["code"].clone()), (json!(9), json!("op")));
    c.send_json(json!({"id": 10, "op": "state", "future_field": [1, 2]}));
    assert!(c.recv().unwrap().get("settings").is_some());
    // An id that is neither a number nor a string cannot be answered by id: bad, with a null id; and a request with no op.
    c.send_json(json!({"id": [1], "op": "state"}));
    let e = c.recv().unwrap();
    assert_eq!((e["id"].clone(), e["error"]["code"].clone()), (Value::Null, json!("bad")));
    c.send_json(json!({"id": 11}));
    let e = c.recv().unwrap();
    assert_eq!((e["id"].clone(), e["error"]["code"].clone()), (json!(11), json!("bad")));
}

#[test]
fn a_garbage_line_before_hello_closes_after_hello_it_is_an_error() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let mut c = Raw::connect(&host.paths);
    c.send("this is not json at all");
    let e = c.recv().unwrap();
    assert_eq!(e["error"]["code"], "bad");
    assert!(c.closed(Duration::from_secs(2)));

    let mut c = Raw::connect(&host.paths);
    c.hello("t");
    c.send("}{ garbage");
    assert_eq!(c.recv().unwrap()["error"]["code"], "bad");
    c.send_json(json!({"id": 3, "op": "state"}));
    assert_eq!(c.recv().unwrap()["id"], 3);
    // Bytes that are not UTF-8.
    c.w.write_all(&[0xff, 0xfe, 0xfd, b'\n']).unwrap();
    assert_eq!(c.recv().unwrap()["error"]["code"], "bad");
}

#[test]
fn a_line_of_nine_megabytes_is_refused_and_others_are_not_held_up() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let other = client(&host.paths, "other");
    let mut c = Raw::connect(&host.paths);
    c.hello("big");
    let mut w = c.w.try_clone().unwrap();
    let writer = std::thread::spawn(move || {
        // The host stops reading at its limit and closes: the rest of the write may fail, which is fine.
        let chunk = vec![b'x'; 1024 * 1024];
        for _ in 0..9 {
            if w.write_all(&chunk).is_err() {
                return;
            }
        }
        let _ = w.write_all(b"\n");
    });
    let e = c.recv().unwrap();
    assert_eq!(e["error"]["code"], "bad");
    assert!(e["error"]["message"].as_str().unwrap().contains("bytes"));
    assert!(c.closed(Duration::from_secs(5)));
    writer.join().unwrap();
    // The host serves on.
    assert_eq!(other.state().unwrap().status.engine, "0.1.0");
    // A line just under the limit is read (and is, here, not a request).
    let mut c = Raw::connect(&host.paths);
    c.hello("edge");
    let mut line = vec![b'y'; MAX_LINE];
    line.push(b'\n');
    c.w.write_all(&line).unwrap();
    assert_eq!(c.recv().unwrap()["error"]["code"], "bad");
    c.send_json(json!({"id": 4, "op": "state"}));
    assert_eq!(c.recv().unwrap()["id"], 4);
}

#[test]
fn an_http_request_gets_one_error_line_and_is_closed() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let mut c = Raw::connect(&host.paths);
    c.w.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nUser-Agent: curl\r\nAccept: */*\r\n\r\n").unwrap();
    let e = c.recv().unwrap();
    assert_eq!(e["error"]["code"], "bad");
    assert!(c.closed(Duration::from_secs(2)));
    assert!(client(&host.paths, "after").state().is_ok());
}

#[test]
fn a_connection_that_says_nothing_is_closed() {
    let h = home();
    let fakes = Fakes::new();
    let mut t = quiet();
    t.hello = Duration::from_millis(300);
    let host = start(h.path(), &fakes, t);
    let mut c = Raw::connect(&host.paths);
    assert!(c.closed(Duration::from_secs(3)));
    assert!(client(&host.paths, "after").state().is_ok());
}

#[test]
fn answers_come_in_any_order() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|t| if t == "slow" { Duration::from_millis(600) } else { Duration::from_millis(1) });
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    wait_loaded(&c, &host);
    let mut raw = Raw::connect(&host.paths);
    raw.hello("t");
    raw.send_json(json!({"id": 1, "op": "suggest", "text": "slow"}));
    raw.send_json(json!({"id": 2, "op": "state"}));
    assert_eq!(raw.recv().unwrap()["id"], 2);
    let first = raw.recv().unwrap();
    assert_eq!(first["id"], 1);
    assert_eq!(first["word"], "ans:slow");
}

#[test]
fn settings_are_checked_and_a_bad_one_changes_nothing() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    let s = c.set(json!({"threads": 4, "quant": "q4", "schedule": "weekly"})).unwrap();
    assert_eq!((s.settings.threads, s.settings.quant, s.settings.schedule), (4, Quant::Q4, Schedule::Weekly));
    for bad in [
        json!({"threads": 33}),
        json!({"threads": 2, "user_weight": 17}),
        json!({"llm": "maybe"}),
        json!({"personalise": "yes"}),
        json!({"nope": 1}),
        json!(["x"]),
    ] {
        let e = c.set(bad.clone()).unwrap_err();
        assert_eq!(e.code(), Some("bad"), "{bad}");
    }
    // The one bad field stopped the good one beside it.
    let s = c.state().unwrap();
    assert_eq!(s.settings.threads, 4);
    assert_eq!(s.settings.user_weight, 4);
    // Limits are inclusive.
    let s = c.set(json!({"threads": 32, "user_weight": 16, "train_threads": 64})).unwrap();
    assert_eq!((s.settings.threads, s.settings.user_weight, s.settings.train_threads), (32, 16, 64));
    let s = c.set(json!({"threads": 0, "user_weight": 1, "train_threads": 0})).unwrap();
    assert_eq!((s.settings.threads, s.settings.user_weight), (0, 1));
    // Shared by every client, and kept in the store.
    assert_eq!(client(&host.paths, "u").state().unwrap().settings.quant, Quant::Q4);
    assert_eq!(fakes_store_quant(&fakes), Quant::Q4);
}

fn fakes_store_quant(f: &Fakes) -> Quant {
    use grayling_host::seams::Store;
    f.store.settings().quant
}

#[test]
fn the_status_is_sent_at_most_every_150_ms_and_ends_on_the_last_change() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let (watcher, rx) = client_events(&host.paths, "watcher");
    watcher.watch(&["state"]).unwrap();
    let c = client(&host.paths, "t");
    // A burst: sixty changes in a few milliseconds.
    for i in 0..60u32 {
        c.set(json!({ "threads": i % 5, "user_weight": 1 + i % 16 })).unwrap();
    }
    let last = c.set(json!({"threads": 7, "user_weight": 9})).unwrap().settings;
    std::thread::sleep(Duration::from_millis(500));
    let events: Vec<Event> = rx.try_iter().collect();
    assert!(!events.is_empty() && events.len() <= 3, "{} events for one burst", events.len());
    let Event::State(s) = events.last().unwrap() else { panic!("not a state event") };
    assert_eq!(s.settings, last);
    // Spaced changes each get through, one at a time, no sooner than the throttle and soon after it.
    let t0 = Instant::now();
    c.set(json!({"threads": 1})).unwrap();
    let Event::State(s) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!() };
    assert_eq!(s.settings.threads, 1);
    assert!(t0.elapsed() >= Duration::from_millis(100), "{:?}", t0.elapsed());
    // A client that does not watch hears nothing.
    let (_quiet, rx2) = client_events(&host.paths, "quiet");
    c.set(json!({"threads": 2})).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert!(rx2.try_recv().is_err());
    // What is watched is replaced, not added to.
    watcher.watch(&["claims"]).unwrap();
    while rx.try_recv().is_ok() {}
    c.set(json!({"threads": 3})).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert!(rx.try_iter().all(|e| !matches!(e, Event::State(_))));
}

#[test]
fn counts_reach_whoever_watches_the_status() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    // As the desktop app has it: one connection of the client watches the status (its settings and tray), another sends the counts
    // (its loop).
    let (watcher, rx) = client_events(&host.paths, "t");
    watcher.watch(&["state"]).unwrap();
    let c = client(&host.paths, "t");
    c.usage(&Counts { shown: 3, taken: 2, ..Default::default() }, None).unwrap();
    let Event::State(s) = rx.recv_timeout(Duration::from_secs(2)).expect("the counts are told") else { panic!("not a state event") };
    assert_eq!((s.status.usage.total.shown, s.status.usage.total.taken), (3, 2));
    // A burst of counts is one message, with all of them.
    for _ in 0..20 {
        c.usage(&Counts { shown: 1, ..Default::default() }, None).unwrap();
    }
    std::thread::sleep(Duration::from_millis(500));
    let events: Vec<Event> = rx.try_iter().collect();
    assert!(!events.is_empty() && events.len() <= 3, "{} events for one burst", events.len());
    let Event::State(s) = events.last().unwrap() else { panic!("not a state event") };
    assert_eq!(s.status.usage.total.shown, 23);
}

#[test]
fn claims_come_and_go_with_connections() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let (desktop, rx) = client_events(&host.paths, "desktop");
    desktop.watch(&["claims"]).unwrap();
    // The claims of everyone now arrive with the watch: there is no request to ask.
    let Event::Claims(a) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!() };
    assert!(a.is_empty());
    let app = |b: &str| App { bundle: Some(b.into()), exe: Some("Hydor".into()), wm_class: None };
    let hydor = client(&host.paths, "hydor");
    hydor.claim(&[app("com.hydor.app")]).unwrap();
    let Event::Claims(a) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!() };
    assert_eq!(a, vec![app("com.hydor.app")]);
    let other = client(&host.paths, "other");
    other.claim(&[app("com.other"), app("com.hydor.app")]).unwrap();
    let Event::Claims(a) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!() };
    assert_eq!(a, vec![app("com.hydor.app"), app("com.other")]);
    // A client's own claims are replaced by what it sends next.
    hydor.claim(&[]).unwrap();
    let Event::Claims(a) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!() };
    assert_eq!(a, vec![app("com.other"), app("com.hydor.app")]);
    // And go when the connection does.
    drop(other);
    let Event::Claims(a) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!() };
    assert!(a.is_empty());
    // A connection with none that ends changes nothing.
    drop(hydor);
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
}

#[test]
fn watching_what_does_not_exist_is_bad() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    assert_eq!(c.watch(&["state", "weather"]).unwrap_err().code(), Some("bad"));
}

#[test]
fn counts_and_kept_words() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    let counts = Counts { shown: 10, taken: 4, ..Default::default() };
    let (u, _) = c.usage(&counts, None).unwrap();
    assert_eq!((u.total.shown, u.total.taken), (10, 4));
    let (u, _) = c.usage(&counts, None).unwrap();
    assert_eq!(u.total.shown, 20);
    // Another client has counts of its own.
    let (u, _) = client(&host.paths, "u").usage(&Counts::default(), None).unwrap();
    assert_eq!(u.total.shown, 0);
    // Wrong ones add nothing.
    let e = c.request("usage", json!({"counts": {"shown": 5001}})).unwrap_err();
    assert_eq!(e.code(), Some("bad"));
    let e = c.request("usage", json!({"counts": {"nonsense": 1}})).unwrap_err();
    assert_eq!(e.code(), Some("bad"));
    assert_eq!(c.state().unwrap().status.usage.total.shown, 20);
    c.request("usage.reset", Value::Null).unwrap();
    assert_eq!(c.state().unwrap().status.usage.total.shown, 0);
    assert_eq!(c.keep("Teh").unwrap(), 1);
    assert_eq!(c.keep("teh").unwrap(), 1);
    assert_eq!(c.keep("don't").unwrap(), 2);
    assert_eq!(c.state().unwrap().status.kept, 2);
    assert_eq!(c.keep("two words").unwrap_err().code(), Some("bad"));
    assert_eq!(c.keep("").unwrap_err().code(), Some("bad"));
    c.request("kept.forget", Value::Null).unwrap();
    assert_eq!(c.state().unwrap().status.kept, 0);
}

#[test]
fn info_lists_the_clients() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let a = client(&host.paths, "alpha");
    let _b = client(&host.paths, "beta");
    let i = a.info().unwrap();
    assert_eq!((i.pid, i.engine.as_str()), (std::process::id(), "0.1.0"));
    let mut names: Vec<_> = i.clients.iter().map(|c| c.client.clone()).collect();
    names.sort();
    assert_eq!(names, ["alpha", "beta"]);
    assert_eq!(i.data, path_str(h.path()));
    assert!(i.log.ends_with("host.log"));
    assert_eq!(i.llama_pid, None);
}

#[test]
fn learning_calls_reach_the_learning_part() {
    let h = home();
    let fakes = Fakes::new();
    let host = start(h.path(), &fakes, quiet());
    let (c, rx) = client_events(&host.paths, "hydor");
    c.learn(LearnAction::Pause).unwrap();
    c.provide(true, 1234).unwrap();
    c.request("texts", json!({"ref": "r1", "user": 3, "agent": 2, "doc": 1, "fresh": 1})).unwrap();
    let calls = fakes.learn.calls.lock().unwrap().clone();
    assert!(calls.contains(&"learn:Pause".to_string()), "{calls:?}");
    let provide = calls.iter().find(|c| c.starts_with("provide:")).unwrap().clone();
    assert!(provide.ends_with(":hydor:true"), "{provide}");
    assert!(calls.contains(&"texts:1:r1".to_string()) || calls.iter().any(|c| c.starts_with("texts:") && c.ends_with(":r1")), "{calls:?}");
    // The learning part sends a provider its `texts` event through the hook.
    let conn: u64 = provide.split(':').nth(1).unwrap().parse().unwrap();
    let hooks = fakes.learn.hooks.lock().unwrap().clone().unwrap();
    let ev = TextsEvent { reference: "r2".into(), file: "/tmp/x".into(), since: 1, until: 2, fresh_since: 3 };
    assert!(hooks.send_texts(conn, ev.clone()));
    let Event::Texts(got) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!() };
    assert_eq!(got, ev);
    assert!(!hooks.send_texts(conn + 99, ev));
    // Ending the connection is told to it.
    drop(c);
    assert!(
        until(Duration::from_secs(2), || fakes.learn.calls.lock().unwrap().iter().any(|c| c.starts_with("disconnected:")).then_some(()))
            .is_some()
    );
}

#[test]
fn the_stand_ins_say_not_available_yet() {
    use grayling_host::seams::Parts;
    let h = home();
    let fakes = Fakes::new();
    let mut parts = fakes.parts();
    parts.learn = std::sync::Arc::new(grayling_host::standins::NoLearn);
    let host = grayling_host::testing::TestHost::start(h.path(), "0.1.0", quiet(), parts).unwrap();
    let c = client(&host.paths, "t");
    assert_eq!(c.learn(LearnAction::Now).unwrap_err().code(), Some("cannot"));
    assert_eq!(c.request("adopt", json!({"usage": {}})).unwrap_err().code(), Some("cannot"));
    let _ = Parts::standard;
}

#[test]
fn a_connection_that_ended_is_not_an_error_for_the_client() {
    let h = home();
    let fakes = Fakes::new();
    let mut host = start(h.path(), &fakes, quiet());
    let c = client(&host.paths, "t");
    host.stop();
    assert!(until(Duration::from_secs(3), || c.is_closed().then_some(())).is_some());
    assert!(matches!(c.state(), Err(ClientError::Closed)));
}
