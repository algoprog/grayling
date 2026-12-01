//! The loop on its own thread, on the real clock, with a fake system and link: the one test here that waits for time to pass.

use grayling_app::bag::Bag;
use grayling_app::fake::{FakeLink, FakeSystem, answer};
use grayling_app::keys::MemoryKeyStore;
use grayling_app::link::Reply;
use grayling_app::system::{App, Key};
use grayling_app::{Config, SettingsFile, SystemClock, spawn};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{what}");
}

#[test]
fn the_loop_on_a_thread_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let sys = FakeSystem::new();
    let link = FakeLink::new();
    link.set_brain(|r| {
        if r.text.ends_with('w') { Reply::Answer(Box::new(answer("orld", ""))) } else { Reply::None(grayling_app::link::NoAnswer::Dropped) }
    });
    let clock = Arc::new(SystemClock::new());
    let bag = Bag::new(dir.path().join("bag"), Box::new(MemoryKeyStore::new()), clock.clone()).shared();
    let handle = spawn(Config {
        system: Box::new(sys.clone()),
        link: Box::new(link.clone()),
        clock,
        settings: SettingsFile::open(dir.path().join("desktop.json")),
        bag,
        speech: grayling_app::run::plain_speech(),
    })
    .unwrap();
    until("the host is known", || link.0.lock().unwrap().sink.is_some());
    sys.focus(App::bundle("com.apple.TextEdit", "TextEdit"), 1, "");
    for c in "Hello w".chars() {
        sys.type_char(c);
        std::thread::sleep(Duration::from_millis(15));
    }
    until("the grey word shows", || sys.shown().grey.is_some_and(|g| g.word == "orld"));
    assert!(sys.armed().contains(&Key::Tab));
    sys.press(Key::Tab);
    until("the word is put in", || sys.text() == "Hello world ");
    // The focus leaves: everything goes at once.
    sys.blur();
    until("hidden", || sys.shown().is_empty() && sys.armed().is_empty());
    assert!(handle.is_running());
    handle.quit();
    assert!(sys.stopped());
    assert!(link.0.lock().unwrap().stopped);
}
