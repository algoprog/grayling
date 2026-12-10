//! The child's side against a local web server: resuming, redirects, stalls, checksums.

mod common;
use common::*;
use grayling_fetch::PlanFile;
use grayling_fetch::download::{Event, FetchError, Options, download_file, part_path};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// No tries again: the first failure is the answer (the tests of the retries say otherwise).
fn opts(stall_secs: u64) -> Options {
    Options::new(Duration::from_secs(stall_secs), Arc::new(AtomicBool::new(false))).with_retry_waits(vec![])
}

/// `n` tries again, `ms` apart.
fn opts_retry(stall_secs: u64, n: usize, ms: u64) -> Options {
    opts(stall_secs).with_retry_waits(vec![Duration::from_millis(ms); n])
}

fn file(url: String, body: &[u8], check: bool) -> PlanFile {
    PlanFile { url, dest: String::new(), bytes: check.then_some(body.len() as u64), sha256: check.then(|| sha(body)), unpack: None }
}

fn get(f: &PlanFile, dest: &Path, o: &Options) -> Result<Vec<Event>, FetchError> {
    let mut ev = vec![];
    download_file(f, dest, o, &mut |e| ev.push(e)).map(|_| ev)
}

fn failed(e: FetchError) -> String {
    match e {
        FetchError::Failed(s) => s,
        FetchError::Stopped => panic!("stopped"),
    }
}

#[test]
fn a_file_comes_whole_with_only_a_generic_user_agent() {
    let body = data(300_000, 1);
    let s = Server::start(&[("/f.bin", Route::File(body.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("sub").join("f.bin");
    let ev = get(&file(s.url("/f.bin"), &body, true), &dest, &opts(5)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
    assert!(!part_path(&dest).exists(), "no part is left");
    assert!(ev.iter().any(|e| matches!(e, Event::Check { .. })), "the check is told");
    assert!(matches!(ev.last(), Some(Event::Check { .. }) | Some(Event::Bytes { .. })));
    let hits = s.hits();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].header("user-agent"), Some("grayling"));
    for (k, _) in &hits[0].headers {
        assert!(["host", "user-agent"].contains(&k.to_ascii_lowercase().as_str()), "no header about the person: {k}");
    }
    // What is there already is not fetched again.
    s.clear();
    get(&file(s.url("/f.bin"), &body, true), &dest, &opts(5)).unwrap();
    assert!(s.hits().is_empty());
}

#[test]
fn without_a_size_or_sum_the_server_says_how_big() {
    let body = data(70_000, 2);
    let s = Server::start(&[("/f", Route::File(body.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    let ev = get(&file(s.url("/f"), &body, false), &dest, &opts(5)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
    assert!(ev.iter().any(|e| matches!(e, Event::Bytes { total, .. } if *total == 70_000)));
}

#[test]
fn a_part_is_resumed_with_a_range() {
    let body = data(200_000, 3);
    let s = Server::start(&[("/f", Route::File(body.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    fs::write(part_path(&dest), &body[..50_000]).unwrap();
    let ev = get(&file(s.url("/f"), &body, true), &dest, &opts(5)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
    let hits = s.hits();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].header("range"), Some("bytes=50000-"));
    assert!(matches!(ev.first(), Some(Event::Bytes { done: 50_000, total: 200_000 })), "{ev:?}");
}

#[test]
fn a_server_that_sends_the_whole_file_again_starts_it_over() {
    let body = data(120_000, 4);
    let s = Server::start(&[("/f", Route::NoRange(body.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    fs::write(part_path(&dest), vec![0xEEu8; 30_000]).unwrap(); // not even the right bytes
    get(&file(s.url("/f"), &body, true), &dest, &opts(5)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
    assert_eq!(s.hits()[0].header("range"), Some("bytes=30000-"));
}

#[test]
fn a_part_that_is_whole_already_is_checked_not_fetched_again() {
    let body = data(40_000, 5);
    let s = Server::start(&[("/f", Route::File(body.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    // Size and sum known: nothing is asked of the server.
    fs::write(part_path(&dest), &body).unwrap();
    get(&file(s.url("/f"), &body, true), &dest, &opts(5)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
    assert!(s.hits().is_empty());
    // Size unknown: the server answers 416 to the range, and the part is taken as whole when the sum says so.
    fs::remove_file(&dest).unwrap();
    fs::write(part_path(&dest), &body).unwrap();
    let mut f = file(s.url("/f"), &body, false);
    f.sha256 = Some(sha(&body));
    get(&f, &dest, &opts(5)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
    assert_eq!(s.hits().len(), 1);
    // A part that is not what the server has (longer than its file): started over once.
    fs::remove_file(&dest).unwrap();
    let mut long = body.clone();
    long.extend_from_slice(&[7; 100]);
    fs::write(part_path(&dest), &long).unwrap();
    get(&f, &dest, &opts(5)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
}

#[test]
fn a_wrong_checksum_removes_the_part() {
    let body = data(50_000, 6);
    let s = Server::start(&[("/f", Route::File(body.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    let mut f = file(s.url("/f"), &body, true);
    f.sha256 = Some(sha(b"something else"));
    let e = failed(get(&f, &dest, &opts(5)).unwrap_err());
    assert!(e.contains("damaged") && e.contains("checksum"), "{e}");
    assert!(!dest.exists() && !part_path(&dest).exists());
}

#[test]
fn a_wrong_size_is_an_error_and_a_file_of_the_wrong_size_is_fetched_again() {
    let body = data(50_000, 7);
    let s = Server::start(&[("/f", Route::NoRange(body.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    let mut f = file(s.url("/f"), &body, false);
    f.bytes = Some(60_000);
    let e = failed(get(&f, &dest, &opts(5)).unwrap_err());
    assert!(e.contains("did not arrive whole"), "{e}");
    assert!(!dest.exists() && !part_path(&dest).exists());
    f.bytes = Some(body.len() as u64);
    // An old file of another size is replaced.
    fs::write(&dest, b"short").unwrap();
    get(&f, &dest, &opts(5)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
}

#[test]
fn a_stall_is_an_error_that_says_so_and_the_part_is_kept() {
    let body = data(100_000, 8);
    let s = Server::start(&[("/f", Route::Stall { prefix: body[..4_000].to_vec(), declared: body.len() })]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    let t = Instant::now();
    let e = failed(get(&file(s.url("/f"), &body, true), &dest, &opts(1)).unwrap_err());
    assert!(e.contains("no data came for 1 second"), "{e}");
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    assert_eq!(fs::read(part_path(&dest)).unwrap(), &body[..4_000], "what came is kept for the next time");
    // And the next time it goes on from there.
    s.set("/f", Route::File(body.clone()));
    get(&file(s.url("/f"), &body, true), &dest, &opts(5)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
    assert_eq!(s.hits().last().unwrap().header("range"), Some("bytes=4000-"));
}

#[test]
fn a_stall_before_any_answer_is_one_too() {
    // A server that accepts and says nothing.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let _hold = std::thread::spawn(move || {
        let held: Vec<_> = l.incoming().take(1).flatten().collect();
        std::thread::sleep(Duration::from_secs(4));
        drop(held);
    });
    let d = tempfile::tempdir().unwrap();
    let f = PlanFile { url: format!("http://127.0.0.1:{port}/f"), dest: String::new(), ..Default::default() };
    let e = failed(get(&f, &d.path().join("f"), &opts(1)).unwrap_err());
    assert!(e.contains("no data came for 1 second"), "{e}");
}

#[test]
fn a_connection_cut_in_the_middle_is_an_error_and_resumes() {
    let body = data(100_000, 9);
    let s = Server::start(&[("/f", Route::CutOff { prefix: body[..10_000].to_vec(), declared: body.len() })]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    let e = failed(get(&file(s.url("/f"), &body, true), &dest, &opts(5)).unwrap_err());
    assert!(e.contains("cut off") || e.contains("failed"), "{e}");
    assert!(!dest.exists());
    let kept = fs::metadata(part_path(&dest)).map(|m| m.len()).unwrap_or(0);
    assert!(kept > 0 && kept <= 10_000, "what came is kept: {kept}");
    s.set("/f", Route::File(body.clone()));
    get(&file(s.url("/f"), &body, true), &dest, &opts(5)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
}

#[test]
fn redirects_are_followed_each_checked() {
    let body = data(30_000, 10);
    let s = Server::start(&[
        ("/a", Route::Redirect { status: 302, to: "/b".into() }),
        ("/b", Route::Redirect { status: 307, to: "c/real.bin".into() }),
        ("/c/real.bin", Route::File(body.clone())),
        ("/loop", Route::Redirect { status: 302, to: "/loop".into() }),
        ("/out", Route::Redirect { status: 302, to: "http://example.com/x".into() }),
    ]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    get(&file(s.url("/a"), &body, true), &dest, &opts(5)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
    let paths: Vec<_> = s.hits().into_iter().map(|h| h.path).collect();
    assert_eq!(paths, ["/a", "/b", "/c/real.bin"]);
    let e = failed(get(&file(s.url("/loop"), &body, true), &d.path().join("g"), &opts(5)).unwrap_err());
    assert!(e.contains("Too many redirects"), "{e}");
    // A redirect to an address that is not https (and not this computer) is refused.
    let e = failed(get(&file(s.url("/out"), &body, true), &d.path().join("h"), &opts(5)).unwrap_err());
    assert!(e.contains("Only https"), "{e}");
}

#[test]
fn errors_from_the_server_are_told() {
    let s = Server::start(&[("/busy", Route::Status(503))]);
    let d = tempfile::tempdir().unwrap();
    let f = |p: &str| PlanFile { url: s.url(p), ..Default::default() };
    let e = failed(get(&f("/missing"), &d.path().join("a"), &opts(5)).unwrap_err());
    assert!(e.contains("404"), "{e}");
    let e = failed(get(&f("/busy"), &d.path().join("b"), &opts(5)).unwrap_err());
    assert!(e.contains("503") && e.contains("Service Unavailable"), "{e}");
    assert!(!d.path().join("a").exists() && !d.path().join("b").exists());
    // Nothing listens there.
    let e = failed(get(&PlanFile { url: "http://127.0.0.1:9/x".into(), ..Default::default() }, &d.path().join("c"), &opts(5)).unwrap_err());
    assert!(e.contains("failed"), "{e}");
}

#[test]
fn only_https_or_this_computer() {
    let d = tempfile::tempdir().unwrap();
    for url in ["http://example.com/x", "ftp://example.com/x", "file:///etc/hostname"] {
        let e = failed(get(&PlanFile { url: url.into(), ..Default::default() }, &d.path().join("f"), &opts(1)).unwrap_err());
        assert!(e.contains("Only https"), "{url}: {e}");
    }
}

#[test]
fn a_cancel_stops_it_and_keeps_the_part() {
    let body = data(200_000, 11);
    let s = Server::start(&[("/f", Route::Slow { body: body.clone(), chunk: 10_000, ms: 100 })]);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    let o = opts(5);
    let flag = o.cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        flag.store(true, Ordering::Relaxed);
    });
    let t = Instant::now();
    let e = get(&file(s.url("/f"), &body, true), &dest, &o).unwrap_err();
    assert_eq!(e, FetchError::Stopped);
    assert!(t.elapsed() < Duration::from_secs(3));
    let kept = fs::metadata(part_path(&dest)).unwrap().len();
    assert!(kept > 0 && kept < body.len() as u64, "{kept}");
    assert!(!dest.exists());
}

// ---- tries again -----------------------------------------------------------------------------------------------------

fn flaky(body: &[u8], drops: usize, after: usize) -> Server {
    Server::start(&[("/f", Route::Flaky { body: body.to_vec(), drops: Arc::new(AtomicUsize::new(drops)), after })])
}

#[test]
fn a_connection_cut_once_is_tried_again_from_where_it_stopped() {
    let body = data(300_000, 12);
    let s = flaky(&body, 1, 40_000);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    let ev = get(&file(s.url("/f"), &body, true), &dest, &opts_retry(5, 5, 10)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body, "whole, and checked");
    assert!(!part_path(&dest).exists());
    let hits = s.hits();
    assert_eq!(hits.len(), 2, "one more try");
    assert_eq!(hits[0].header("range"), None);
    let from: u64 =
        hits[1].header("range").and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.strip_suffix('-')).unwrap().parse().unwrap();
    assert!(from > 0 && from <= 40_000, "it goes on from what came: {from}");
    assert!(ev.iter().any(|e| matches!(e, Event::Check { .. })));
}

#[test]
fn a_connection_cut_twice_is_tried_again_twice_and_the_progress_never_goes_back() {
    let body = data(400_000, 13);
    let s = flaky(&body, 2, 60_000);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    let ev = get(&file(s.url("/f"), &body, true), &dest, &opts_retry(5, 5, 10)).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), body);
    assert_eq!(s.hits().len(), 3);
    let mut last = 0;
    for e in &ev {
        if let Event::Bytes { done, total } = e {
            assert!(*done >= last, "{done} after {last}");
            assert_eq!(*total, body.len() as u64);
            last = *done;
        }
    }
    assert_eq!(last, body.len() as u64);
}

#[test]
fn it_gives_up_after_its_tries_and_says_how_many_were_made() {
    let body = data(200_000, 14);
    let s = flaky(&body, 100, 5_000);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("f");
    let e = failed(get(&file(s.url("/f"), &body, true), &dest, &opts_retry(5, 3, 5)).unwrap_err());
    assert!(e.contains("cut off") && e.contains("after 4 tries"), "{e}");
    assert_eq!(s.hits().len(), 4, "the first and three more");
    assert!(!dest.exists());
    assert!(fs::metadata(part_path(&dest)).unwrap().len() > 0, "what came is kept");
    // With no tries again the answer is the first failure, and it does not speak of tries.
    let e = failed(get(&file(s.url("/f"), &body, true), &dest, &opts(5)).unwrap_err());
    assert!(!e.contains("tries"), "{e}");
}

#[test]
fn a_server_that_is_busy_is_tried_again_and_a_stall_too() {
    let s = Server::start(&[("/busy", Route::Status(503)), ("/limit", Route::Status(429))]);
    let d = tempfile::tempdir().unwrap();
    let f = |p: &str| PlanFile { url: s.url(p), ..Default::default() };
    let e = failed(get(&f("/busy"), &d.path().join("a"), &opts_retry(5, 2, 5)).unwrap_err());
    assert!(e.contains("503") && e.contains("after 3 tries"), "{e}");
    assert_eq!(s.hits_for("/busy").len(), 3);
    let e = failed(get(&f("/limit"), &d.path().join("b"), &opts_retry(5, 1, 5)).unwrap_err());
    assert!(e.contains("429") && e.contains("after 2 tries"), "{e}");
    // A stall is one too: a second try finds the server well.
    let body = data(50_000, 15);
    let stalls = Server::start(&[("/s", Route::Stall { prefix: body[..4_000].to_vec(), declared: body.len() })]);
    let dest = d.path().join("c");
    let e = failed(get(&file(stalls.url("/s"), &body, true), &dest, &opts_retry(1, 1, 5)).unwrap_err());
    assert!(e.contains("no data came for 1 second") && e.contains("after 2 tries"), "{e}");
    assert_eq!(stalls.hits().len(), 2);
}

#[test]
fn nothing_listening_is_tried_again_too() {
    let d = tempfile::tempdir().unwrap();
    let f = PlanFile { url: "http://127.0.0.1:9/x".into(), ..Default::default() };
    let e = failed(get(&f, &d.path().join("c"), &opts_retry(5, 2, 5)).unwrap_err());
    assert!(e.contains("after 3 tries"), "{e}");
}

#[test]
fn what_will_not_pass_is_not_tried_again() {
    let body = data(50_000, 16);
    let s = Server::start(&[
        ("/gone", Route::Status(404)),
        ("/denied", Route::Status(403)),
        ("/f", Route::File(body.clone())),
        ("/out", Route::Redirect { status: 302, to: "http://example.com/x".into() }),
    ]);
    let d = tempfile::tempdir().unwrap();
    let o = opts_retry(5, 3, 5);
    for (p, code) in [("/gone", "404"), ("/denied", "403")] {
        let e = failed(get(&PlanFile { url: s.url(p), ..Default::default() }, &d.path().join("a"), &o).unwrap_err());
        assert!(e.contains(code) && !e.contains("tries"), "{e}");
        assert_eq!(s.hits_for(p).len(), 1, "{p} is asked once");
    }
    // A wrong checksum is not tried again either (the same bytes would come).
    let mut f = file(s.url("/f"), &body, true);
    f.sha256 = Some(sha(b"something else"));
    let e = failed(get(&f, &d.path().join("b"), &o).unwrap_err());
    assert!(e.contains("checksum") && !e.contains("tries"), "{e}");
    assert_eq!(s.hits_for("/f").len(), 1);
    // Nor an address that is not allowed.
    let e = failed(get(&file(s.url("/out"), &body, true), &d.path().join("c"), &o).unwrap_err());
    assert!(e.contains("Only https") && !e.contains("tries"), "{e}");
    assert_eq!(s.hits_for("/out").len(), 1);
}

#[test]
fn a_stop_during_a_wait_ends_it_at_once() {
    let s = Server::start(&[("/busy", Route::Status(503))]);
    let d = tempfile::tempdir().unwrap();
    let o = opts(5).with_retry_waits(vec![Duration::from_secs(30)]);
    let flag = o.cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        flag.store(true, Ordering::Relaxed);
    });
    let t = Instant::now();
    let e = get(&PlanFile { url: s.url("/busy"), ..Default::default() }, &d.path().join("a"), &o).unwrap_err();
    assert_eq!(e, FetchError::Stopped);
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    assert_eq!(s.hits().len(), 1);
}

#[test]
fn the_usual_waits_are_two_five_fifteen_thirty_and_sixty_seconds() {
    let o = Options::new(Duration::from_secs(60), Arc::new(AtomicBool::new(false)));
    let secs: Vec<u64> = o.retry_waits.iter().map(|d| d.as_secs()).collect();
    assert_eq!(secs, [2, 5, 15, 30, 60]);
}
