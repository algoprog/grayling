//! One host per person and computer: the lock, the socket, finding or starting the host from many clients at once, a stale socket
//! after a kill -9, replacing a host by a newer client's, and ending when idle. These start the real `grayling serve`.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

use common::*;
use grayling_host::testing::Fakes;
use grayling_protocol::client::{Client, ClientError};
use grayling_protocol::messages::*;
use grayling_protocol::paths::Paths;
use serde_json::json;

const SECS: Duration = Duration::from_secs(10);

/// What a thread of a test sent when it ended, waited for for at most 60 s (a client gives up after 15 s by itself; this is for what
/// it cannot: a thread that does not come back at all).
fn ended_in_time<T>(rx: &std::sync::mpsc::Receiver<T>, round: usize, what: &str) -> T {
    match rx.recv_timeout(Duration::from_secs(60)) {
        Ok(v) => v,
        Err(_) => panic!("round {round}: {what} did not end in 60 s"),
    }
}

fn real_opts(paths: &Paths, name: &str, engine: &str) -> grayling_protocol::client::Options {
    let mut o = opts(paths, name);
    o.program = Some(binary());
    o.engine = engine.into();
    o.env = vec![("GRAYLING_TEST_VERSION".into(), engine.into())];
    o
}

fn kill9(pid: u32) {
    #[allow(unsafe_code)]
    // SAFETY: kill(2) on a process id this test started.
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

#[test]
fn two_serves_at_the_same_moment_one_ends_quietly_and_both_clients_use_the_other() {
    for round in 0..20 {
        let h = home();
        let paths = Paths::for_home(h.path()).unwrap();
        let _end = Cleanup(paths.clone());
        let go = Arc::new(Barrier::new(4));
        // Two hosts and two clients (which start one if they find none), all at once. Each ends in a message to this thread, which
        // waits for it for a limited time: a thread that does not end is a failed test that says which, not a test that hangs.
        let spawn = |go: Arc<Barrier>| {
            let home = h.path().to_path_buf();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                go.wait();
                drop(tx.send(spawn_serve(&home, &[], &[])));
            });
            rx
        };
        let (s1, s2) = (spawn(go.clone()), spawn(go.clone()));
        let pids = Arc::new(Mutex::new(Vec::new()));
        let clients: Vec<_> = (0..2)
            .map(|i| {
                let (go, paths, pids) = (go.clone(), paths.clone(), pids.clone());
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    go.wait();
                    let c = Client::connect_or_start(&real_opts(&paths, &format!("c{i}"), "0.1.0"), |_| {});
                    if let Ok(c) = &c {
                        pids.lock().unwrap().push(c.host().pid);
                    }
                    drop(tx.send(c));
                });
                rx
            })
            .collect();
        let (mut a, mut b) =
            (ended_in_time(&s1, round, "the first serve to start"), ended_in_time(&s2, round, "the second serve to start"));
        let cs: Vec<Client> = clients
            .iter()
            .enumerate()
            .map(|(i, rx)| {
                ended_in_time(rx, round, &format!("client c{i}'s connect_or_start"))
                    .unwrap_or_else(|e| panic!("round {round}: client c{i}: {e}"))
            })
            .collect();
        // Both clients are on one host.
        let p = pids.lock().unwrap().clone();
        assert_eq!(p[0], p[1], "round {round}: the clients are on different hosts");
        // Of the two `serve` we started, at most one is still running (the other found the lock held and ended with 0): and a
        // host that a client started is, if the clients won, the one that runs.
        let (ra, rb) = (wait_exit(&mut a, Duration::from_millis(1500)), wait_exit(&mut b, Duration::from_millis(1500)));
        for r in [ra, rb].into_iter().flatten() {
            assert!(r.success(), "round {round}: a second host ends with code 0, got {r:?}");
        }
        let alive = hosts_of(h.path());
        assert_eq!(alive.len(), 1, "round {round}: hosts running: {alive:?}");
        assert_eq!(alive[0], p[0]);
        // The lock holder is the one the clients are on, and it has both of them.
        let info = cs[0].info().unwrap();
        assert_eq!(info.pid, p[0]);
        assert_eq!(info.clients.len(), 2);
        cs[0].stop().unwrap();
        for mut c in [a, b] {
            if wait_exit(&mut c, SECS).is_none() {
                let _ = c.kill();
                panic!("round {round}: a host did not end after stop");
            }
        }
        assert!(until(SECS, || hosts_of(h.path()).is_empty().then_some(())).is_some(), "round {round}: still running");
    }
}

#[test]
fn eight_threads_connecting_at_once_start_exactly_one_host() {
    for round in 0..3 {
        let h = home();
        let paths = Paths::for_home(h.path()).unwrap();
        let _end = Cleanup(paths.clone());
        let go = Arc::new(Barrier::new(8));
        let ts: Vec<_> = (0..8)
            .map(|i| {
                let (go, paths) = (go.clone(), paths.clone());
                std::thread::spawn(move || {
                    go.wait();
                    let c = Client::connect_or_start(&real_opts(&paths, &format!("t{i}"), "0.1.0"), |_| {}).unwrap();
                    (c.host().pid, c)
                })
            })
            .collect();
        let got: Vec<(u32, Client)> = ts.into_iter().map(|t| t.join().unwrap()).collect();
        let mut pids: Vec<u32> = got.iter().map(|g| g.0).collect();
        pids.dedup();
        assert_eq!(pids.len(), 1, "round {round}: {pids:?}");
        // The programs the other seven started have ended (each found the lock held), leaving the one host.
        assert!(until(SECS, || (hosts_of(h.path()) == pids).then_some(())).is_some(), "round {round}: running: {:?}", hosts_of(h.path()));
        assert_eq!(got[0].1.info().unwrap().clients.len(), 8);
        got[0].1.stop().unwrap();
        assert!(until(SECS, || hosts_of(h.path()).is_empty().then_some(())).is_some());
    }
}

#[test]
fn a_stale_socket_after_a_kill_9_is_replaced() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    let c = Client::connect_or_start(&real_opts(&paths, "t", "0.1.0"), |_| {}).unwrap();
    let old = c.host().pid;
    let grayling_protocol::paths::Socket::Unix(sock) = paths.socket.clone() else { panic!() };
    assert!(sock.exists());
    kill9(old);
    assert!(until(SECS, || c.is_closed().then_some(())).is_some());
    assert!(until(SECS, || (!hosts_of(h.path()).contains(&old)).then_some(())).is_some());
    // The file is still there, and nothing answers on it; the lock the kernel let go of.
    assert!(sock.exists(), "a killed host leaves its socket file");
    assert!(h.path().join("engine.json").exists());
    assert!(matches!(Client::connect(&opts(&paths, "t"), |_| {}), Err(ClientError::Start(_))));
    let again = Client::connect_or_start(&real_opts(&paths, "t", "0.1.0"), |_| {}).unwrap();
    assert_ne!(again.host().pid, old);
    assert_eq!(again.state().unwrap().status.engine, "0.1.0");
    let info: EngineFile = serde_json::from_slice(&std::fs::read(h.path().join("engine.json")).unwrap()).unwrap();
    assert_eq!(info.pid, again.host().pid);
    again.stop().unwrap();
}

#[test]
fn a_file_that_is_not_a_socket_is_never_removed() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let grayling_protocol::paths::Socket::Unix(sock) = paths.socket.clone() else { panic!() };
    std::fs::create_dir_all(sock.parent().unwrap()).unwrap();
    std::fs::write(&sock, "precious").unwrap();
    let mut s = spawn_serve(h.path(), &[], &[]);
    let st = wait_exit(&mut s, SECS).expect("serve ends");
    assert_eq!(st.code(), Some(1));
    assert_eq!(std::fs::read_to_string(&sock).unwrap(), "precious");
}

#[test]
fn a_second_serve_ends_with_0_or_with_3_when_asked() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    let mut first = spawn_serve(h.path(), &[], &[]);
    assert!(until(SECS, || Client::connect(&opts(&paths, "t"), |_| {}).ok()).is_some());
    let mut quiet_one = spawn_serve(h.path(), &[], &[]);
    assert_eq!(wait_exit(&mut quiet_one, SECS).unwrap().code(), Some(0));
    let mut loud_one = spawn_serve(h.path(), &["--or-fail"], &[]);
    assert_eq!(wait_exit(&mut loud_one, SECS).unwrap().code(), Some(3));
    // The first goes on.
    assert!(first.try_wait().unwrap().is_none());
    client(&paths, "t").stop().unwrap();
    assert_eq!(wait_exit(&mut first, SECS).unwrap().code(), Some(0));
}

#[test]
fn what_it_makes_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    let c = Client::connect_or_start(&real_opts(&paths, "t", "0.1.0"), |_| {}).unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let grayling_protocol::paths::Socket::Unix(sock) = paths.socket.clone() else { panic!() };
    assert_eq!(mode(&paths.data), 0o700);
    assert_eq!(mode(sock.parent().unwrap()), 0o700);
    assert_eq!(mode(&sock), 0o600);
    for f in ["engine.lock", "engine.json", "host.log"] {
        assert_eq!(mode(&paths.data.join(f)), 0o600, "{f}");
    }
    // The program it started has a short environment and no terminal.
    let cmd = std::fs::read(format!("/proc/{}/environ", c.host().pid)).map(|b| String::from_utf8_lossy(&b).to_string());
    if let Ok(env) = cmd {
        let names: Vec<&str> = env.split('\0').filter_map(|v| v.split('=').next()).collect();
        for n in names.iter().filter(|n| !n.is_empty()) {
            assert!(
                [
                    "PATH",
                    "HOME",
                    "USER",
                    "LANG",
                    "LC_ALL",
                    "TMPDIR",
                    "XDG_RUNTIME_DIR",
                    "XDG_DATA_HOME",
                    "XDG_CACHE_HOME",
                    "GRAYLING_HOME",
                    "GRAYLING_TEST_VERSION",
                    "HF_ENDPOINT",
                    "GRAYLING_TEST_TIMINGS"
                ]
                .contains(n),
                "{n} should not reach the host"
            );
        }
    }
    c.stop().unwrap();
}

#[test]
fn it_ends_when_no_client_has_been_connected_for_a_while() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    // With nobody ever connecting: after the time.
    let t0 = Instant::now();
    let mut s = spawn_serve(h.path(), &["--idle-exit", "1"], &[]);
    let st = wait_exit(&mut s, SECS).expect("ended by itself");
    assert_eq!(st.code(), Some(0));
    let took = t0.elapsed();
    assert!(took >= Duration::from_millis(900) && took < Duration::from_secs(5), "{took:?}");
    assert!(!paths.info.exists());
    let grayling_protocol::paths::Socket::Unix(sock) = paths.socket.clone() else { panic!() };
    assert!(!sock.exists(), "its socket file goes with it");
    // With a client: not while it is connected, and a second after it goes.
    let mut s = spawn_serve(h.path(), &["--idle-exit", "1"], &[]);
    let c = until(SECS, || Client::connect(&opts(&paths, "t"), |_| {}).ok()).unwrap();
    std::thread::sleep(Duration::from_millis(2200));
    assert!(s.try_wait().unwrap().is_none(), "ended while a client was connected");
    assert!(c.state().is_ok());
    let t0 = Instant::now();
    drop(c);
    assert_eq!(wait_exit(&mut s, SECS).expect("ended after the client left").code(), Some(0));
    assert!(t0.elapsed() >= Duration::from_millis(800), "{:?}", t0.elapsed());
    // The hidden timings do the same for tests of the program.
    let mut s = spawn_serve(h.path(), &[], &[("GRAYLING_TEST_TIMINGS", "idle_exit=300")]);
    assert!(wait_exit(&mut s, SECS).is_some());
}

#[test]
fn it_does_not_end_while_something_is_being_learned() {
    let h = home();
    let fakes = Fakes::new();
    fakes.learn.active.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut t = quiet();
    t.idle_exit = Duration::from_millis(400);
    let mut host = start(h.path(), &fakes, t);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(host.wait(Duration::from_millis(10)).is_none(), "ended while learning");
    fakes.learn.active.store(false, std::sync::atomic::Ordering::SeqCst);
    let why = host.wait(SECS).expect("ends once nothing is learned");
    assert_eq!(why, grayling_host::service::End::Idle);
    // A run saves its place as the host ends.
    assert!(fakes.learn.calls.lock().unwrap().contains(&"stop".to_string()));
}

#[test]
fn stop_ends_it_with_its_files_and_the_lock_free_for_the_next() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    let mut s = spawn_serve(h.path(), &[], &[]);
    let c = until(SECS, || Client::connect(&opts(&paths, "t"), |_| {}).ok()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    c.on_close(move || {
        let _ = tx.send(Instant::now());
    });
    c.stop().unwrap();
    rx.recv_timeout(SECS).expect("the connection closes");
    // By the time the client sees its connection close, the lock is let go of: a new host takes it at once.
    let mut next = spawn_serve(h.path(), &["--or-fail"], &[]);
    assert!(until(SECS, || Client::connect(&opts(&paths, "t"), |_| {}).ok()).is_some(), "a new host did not come up");
    assert!(next.try_wait().unwrap().is_none());
    assert_eq!(wait_exit(&mut s, SECS).unwrap().code(), Some(0));
    client(&paths, "t").stop().unwrap();
    assert_eq!(wait_exit(&mut next, SECS).unwrap().code(), Some(0));
}

#[test]
fn stop_if_alone_ends_the_host_only_when_the_asker_is_its_only_client() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    let mut s = spawn_serve(h.path(), &[], &[]);
    let a = until(SECS, || Client::connect(&opts(&paths, "a"), |_| {}).ok()).unwrap();
    let b = Client::connect(&opts(&paths, "b"), |_| {}).unwrap();
    // Another client is connected: the host says it goes on, and does.
    assert!(!a.stop_if_alone(Duration::from_secs(5)).unwrap());
    assert!(b.state().is_ok());
    assert!(a.state().is_ok());
    assert!(s.try_wait().unwrap().is_none());
    // The other one leaves (the host notices a moment later): alone, it ends.
    b.close();
    let ended = until(SECS, || match a.stop_if_alone(Duration::from_secs(5)) {
        Ok(true) => Some(()),
        _ => None,
    });
    assert!(ended.is_some(), "the host did not say it was ending");
    assert_eq!(wait_exit(&mut s, SECS).unwrap().code(), Some(0));
}

#[test]
fn bye_lets_go_of_the_connection_at_once() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    let mut s = spawn_serve(h.path(), &[], &[]);
    let a = until(SECS, || Client::connect(&opts(&paths, "a"), |_| {}).ok()).unwrap();
    let b = Client::connect(&opts(&paths, "b"), |_| {}).unwrap();
    assert_eq!(a.info().unwrap().clients.len(), 2);
    assert!(b.request("bye", json!({})).is_ok());
    // The host has forgotten b by the time a's next request is answered.
    assert!(until(SECS, || (a.info().unwrap().clients.len() == 1).then_some(())).is_some());
    assert!(b.state().is_err(), "the connection is closed");
    a.stop().unwrap();
    assert_eq!(wait_exit(&mut s, SECS).unwrap().code(), Some(0));
}

#[test]
fn a_newer_client_replaces_an_older_host_and_the_others_reconnect() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    // An old host (0.1.0) that may be replaced at once, with a client on it that watches and claims.
    let mut old_opts = real_opts(&paths, "hydor", "0.1.0");
    old_opts.env.push(("GRAYLING_TEST_TIMINGS".into(), "replace_min_age=0".into()));
    let (tx, rx) = std::sync::mpsc::channel();
    let a = Client::connect_or_start(&old_opts, move |e| drop(tx.send(e))).unwrap();
    assert_eq!(a.host().engine, "0.1.0");
    let old_pid = a.host().pid;
    let app = App { bundle: Some("com.hydor.app".into()), exe: Some("Hydor".into()), wm_class: None };
    a.claim(std::slice::from_ref(&app)).unwrap();
    a.watch(&["claims"]).unwrap();
    let closed = Arc::new(Mutex::new(None));
    let c2 = closed.clone();
    a.on_close(move || *c2.lock().unwrap() = Some(Instant::now()));

    // A client with a newer program (0.2.0): the old host hands over, and the new one is started from its program.
    let new_opts = real_opts(&paths, "desktop", "0.2.0");
    let b = Client::connect_or_start(&new_opts, |_| {}).unwrap();
    assert_eq!(b.host().engine, "0.2.0");
    assert_ne!(b.host().pid, old_pid);
    assert!(until(SECS, || closed.lock().unwrap().map(|_| ())).is_some(), "the old host's clients were closed");
    assert!(until(SECS, || (!hosts_of(h.path()).contains(&old_pid)).then_some(())).is_some(), "the old host ended");
    // The client that was on the old host connects again, and finds the new one (an older client uses a newer host); what it
    // watched and claimed is put back.
    b.watch(&["claims"]).unwrap();
    let _ = rx.try_iter().count();
    let a2 = a.reconnect().unwrap();
    assert_eq!(a2.host().pid, b.host().pid);
    assert_eq!(a2.host().engine, "0.2.0");
    assert_eq!(b.info().unwrap().clients.len(), 2);
    let all: Vec<_> = (0..40).filter_map(|_| rx.recv_timeout(Duration::from_millis(100)).ok()).collect();
    let _ = all;
    // (The new host has a's claim again: b is told of it when it watches.)
    let (tx2, rx2) = std::sync::mpsc::channel();
    let b2 = Client::connect(&new_opts, move |e| drop(tx2.send(e))).unwrap();
    b2.watch(&["claims"]).unwrap();
    let Event::Claims(apps) = rx2.recv_timeout(SECS).unwrap() else { panic!() };
    assert_eq!(apps, vec![app]);
    // Nothing is replaced again by the older client: no ping-pong.
    assert_eq!(a2.host().pid, b.host().pid);
    b.stop().unwrap();
}

#[test]
fn a_host_that_was_just_started_refuses_to_be_replaced() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    // The default rule: a host younger than 10 s says busy.
    let a = Client::connect_or_start(&real_opts(&paths, "a", "0.2.0"), |_| {}).unwrap();
    let pid = a.host().pid;
    // A client with a still newer program is served by it (no replacing, so no taking turns).
    let b = Client::connect_or_start(&real_opts(&paths, "b", "0.3.0"), |_| {}).unwrap();
    assert_eq!((b.host().pid, b.host().engine.as_str()), (pid, "0.2.0"));
    // The request itself is refused with `busy`.
    assert_eq!(b.request("replace", json!({"engine": "0.3.0"})).unwrap_err().code(), Some("busy"));
    // And one that is not newer than the host is refused too.
    assert_eq!(b.request("replace", json!({"engine": "0.1.0"})).unwrap_err().code(), Some("busy"));
    assert!(a.state().is_ok(), "the host is still serving");
    a.stop().unwrap();
}

#[test]
fn replacing_is_refused_for_an_equal_or_older_program_even_when_old_enough() {
    let h = home();
    let fakes = Fakes::new();
    let mut t = quiet();
    t.replace_min_age = Duration::ZERO;
    let host = start(h.path(), &fakes, t);
    let c = client(&host.paths, "t");
    assert_eq!(c.request("replace", json!({"engine": "0.1.0"})).unwrap_err().code(), Some("cannot"));
    assert_eq!(c.request("replace", json!({"engine": "0.0.9"})).unwrap_err().code(), Some("cannot"));
    assert!(c.state().is_ok());
}

#[test]
fn a_replaced_host_finishes_what_it_decodes_stops_taking_requests_and_closes_everyone() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|_| Duration::from_millis(500));
    let mut t = quiet();
    t.replace_min_age = Duration::ZERO;
    let mut host = start(h.path(), &fakes, t);
    let worker = client(&host.paths, "worker");
    let asker = client(&host.paths, "asker");
    wait_loaded(&worker, &host);
    let (_, answer) = worker.suggest_async(&req("in flight")).unwrap();
    assert!(fakes.script.wait_for("suggest:in flight", SECS).is_some());
    assert!(asker.request("replace", json!({"engine": "0.2.0"})).is_ok());
    // From now on: the error `replaced`.
    assert_eq!(worker.state().unwrap_err().code(), Some("replaced"));
    // What was being decoded is finished and answered.
    match answer.recv_timeout(SECS).unwrap().unwrap() {
        Suggestion::Answer(a) => assert_eq!(a.word, "ans:in flight"),
        other => panic!("{other:?}"),
    }
    // Everyone is closed, and it ends, within five seconds, with its files gone.
    let why = host.wait(Duration::from_secs(5)).expect("ended within 5 s");
    assert_eq!(why, grayling_host::service::End::Replaced);
    assert!(until(SECS, || (worker.is_closed() && asker.is_closed()).then_some(())).is_some());
    assert!(!host.paths.info.exists());
    // A client that comes now finds no host (and so starts its own).
    assert!(Client::connect(&opts(&host.paths, "late"), |_| {}).is_err());
}

#[test]
fn a_socket_path_that_is_too_long_moves_to_tmp() {
    let base = home();
    let mut deep = base.path().to_path_buf();
    for _ in 0..4 {
        deep.push("a-quite-long-folder-name-0123456789");
    }
    std::fs::create_dir_all(&deep).unwrap();
    let paths = Paths::for_home(&deep).unwrap();
    let grayling_protocol::paths::Socket::Unix(sock) = paths.socket.clone() else { panic!() };
    assert!(sock.to_string_lossy().starts_with("/tmp/grayling-"), "{sock:?}");
    assert!(sock.as_os_str().len() <= 100);
    let _end = Cleanup(paths.clone());
    let c = Client::connect_or_start(&real_opts(&paths, "t", "0.1.0"), |_| {}).unwrap();
    assert!(c.state().is_ok());
    c.stop().unwrap();
    assert!(until(SECS, || (!sock.exists()).then_some(())).is_some());
    // The folder in /tmp is ours alone.
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(sock.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    }
    let _ = std::fs::remove_dir(sock.parent().unwrap());
}

#[test]
fn a_client_without_a_program_does_not_start_one() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let e = Client::connect_or_start(&opts(&paths, "t"), |_| {}).err().expect("an error");
    assert!(matches!(e, ClientError::Start(_)), "{e}");
}

#[test]
fn a_program_that_cannot_start_is_an_error_not_a_wait() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let mut o = opts(&paths, "t");
    o.program = Some(h.path().join("no-such-program"));
    let t0 = Instant::now();
    assert!(matches!(Client::connect_or_start(&o, |_| {}), Err(ClientError::Start(_))));
    assert!(t0.elapsed() < Duration::from_secs(2));
    // And one that starts and fails: its exit code is the error, at once.
    let mut o = opts(&paths, "t");
    // `false` is /bin/false on Linux and /usr/bin/false on macOS.
    let false_program = ["/bin/false", "/usr/bin/false"].into_iter().find(|p| Path::new(p).exists()).expect("a false program");
    o.program = Some(false_program.into());
    let t0 = Instant::now();
    let e = Client::connect_or_start(&o, |_| {}).err().unwrap();
    assert!(e.to_string().contains("could not start"), "{e}");
    assert!(t0.elapsed() < Duration::from_secs(3));
}

#[test]
fn many_requests_from_many_threads_are_each_answered_by_its_id() {
    let h = home();
    let fakes = Fakes::new();
    fakes.script.set_delay(|_| Duration::from_millis(1));
    let host = start(h.path(), &fakes, quiet());
    let c = Arc::new(client(&host.paths, "t"));
    wait_loaded(&c, &host);
    let ts: Vec<_> = (0..8)
        .map(|i| {
            let c = c.clone();
            std::thread::spawn(move || {
                for j in 0..25 {
                    let text = format!("thread {i} request {j}");
                    match c.suggest(&req(&text)).unwrap() {
                        Suggestion::Answer(a) => assert_eq!(a.word, format!("ans:{text}")),
                        other => panic!("{other:?}"),
                    }
                    assert!(c.state().is_ok());
                }
            })
        })
        .collect();
    for t in ts {
        t.join().unwrap();
    }
}

#[test]
fn the_guard_ends_the_llama_server_when_the_host_has_gone_and_itself_when_the_llama_server_has() {
    use std::process::{Command, Stdio};
    let sleeper = |secs: &str| Command::new("sleep").arg(secs).stdin(Stdio::null()).spawn().unwrap();
    let guard = |host: u32, llama: u32| {
        Command::new(BIN)
            .args(["__llama-guard", &host.to_string(), &llama.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };
    // The host goes: the llama-server is killed, and the guard ends.
    let (mut host, mut llama) = (sleeper("300"), sleeper("301"));
    let mut g = guard(host.id(), llama.id());
    std::thread::sleep(Duration::from_millis(1200));
    assert!(g.try_wait().unwrap().is_none(), "the guard waits while both run");
    assert!(llama.try_wait().unwrap().is_none());
    host.kill().unwrap();
    host.wait().unwrap();
    let t0 = Instant::now();
    let st = wait_exit(&mut llama, SECS).expect("the llama-server was killed with the host");
    assert!(!st.success());
    assert!(t0.elapsed() < Duration::from_secs(4), "{:?}", t0.elapsed());
    assert_eq!(wait_exit(&mut g, SECS).expect("the guard ended").code(), Some(0));
    // The llama-server goes first (stopped by the host): the guard ends and the host is left alone.
    let (mut host, mut llama) = (sleeper("302"), sleeper("303"));
    let mut g = guard(host.id(), llama.id());
    std::thread::sleep(Duration::from_millis(700));
    llama.kill().unwrap();
    llama.wait().unwrap();
    assert_eq!(wait_exit(&mut g, SECS).expect("the guard ended").code(), Some(0));
    assert!(host.try_wait().unwrap().is_none(), "the host was not touched");
    host.kill().unwrap();
    host.wait().unwrap();
}

/// With `PR_SET_PDEATHSIG` the llama-server ends when the *thread* that started it ends: it is started from a thread that lives as long as the
/// host, and one started through the host is still there long after the runtime's blocking threads (10 s idle) have gone.
#[cfg(target_os = "linux")]
#[test]
fn a_llama_server_started_by_the_host_is_still_there_on_an_idle_runtime_30_s_later() {
    use std::process::{Command, Stdio};
    let h = home();
    let dir = h.path().join("llama");
    std::fs::create_dir_all(&dir).unwrap();
    // The stand-in (docs/host.md): a copy of the program under the name llama-server, and a file for the model.
    let llama = dir.join("llama-server");
    std::fs::copy(BIN, &llama).unwrap();
    let gguf = dir.join("model.gguf");
    std::fs::write(&gguf, b"x").unwrap();
    std::fs::write(h.path().join("settings.json"), br#"{"llm":"on"}"#).unwrap();
    let envs: Vec<(&str, String)> = vec![
        ("GRAYLING_HOME", h.path().display().to_string()),
        ("GRAYLING_FAKE", "1".into()),
        ("GRAYLING_LLAMA_SERVER", llama.display().to_string()),
        ("GRAYLING_GGUF", gguf.display().to_string()),
        ("GRAYLING_TEST_TIMINGS", "idle_exit=3600000".into()),
    ];
    let run = |args: &[&str]| Command::new(BIN).args(args).envs(envs.clone()).stdin(Stdio::null()).stderr(Stdio::null()).output().unwrap();
    let llama_pid = || -> Option<u32> {
        let o = run(&["info"]);
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).ok()?;
        v["llamaPid"].as_u64().or_else(|| v["llama_pid"].as_u64()).map(|p| p as u32)
    };
    let mut host = spawn_serve(h.path(), &[], &envs.iter().map(|(k, v)| (*k, v.as_str())).collect::<Vec<_>>());
    let t0 = Instant::now();
    let pid = loop {
        let _ = run(&["suggest", "Please send me your ques", "--json"]);
        if let Some(p) = llama_pid() {
            break p;
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "the llama-server did not start");
        std::thread::sleep(Duration::from_millis(300));
    };
    assert!(std::path::Path::new(&format!("/proc/{pid}")).exists());
    std::thread::sleep(Duration::from_secs(32));
    assert!(std::path::Path::new(&format!("/proc/{pid}")).exists(), "the llama-server went away while the host lived");
    assert_eq!(llama_pid(), Some(pid), "the host still says it is the same one");
    host.kill().unwrap();
    host.wait().unwrap();
    // ...and with the host killed it goes.
    let t1 = Instant::now();
    while std::path::Path::new(&format!("/proc/{pid}")).exists() && t1.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists(), "the llama-server stayed after the host was killed");
}
