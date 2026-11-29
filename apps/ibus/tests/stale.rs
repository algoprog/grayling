//! No stale word: the property test. The input method sees a key before the program's text changes, so what it knows of the text is behind.
//! Here the real loop of `grayling-app` runs on `IbusSystem` with a manual clock, and a program that types, deletes and sends its text
//! (before each key as GTK does, and on request) while the host's answers come in any order and late. After every step:
//!
//! * what shows as grey text is a continuation of the word the program's text really ends with (never `stion` for `que`);
//! * everything the engine types into the program (Tab) completes the word as it stands (never twice, never for other text).
#![cfg(target_os = "linux")]

use grayling_app::SettingsFile;
use grayling_app::bag::Bag;
use grayling_app::clock::Clock;
use grayling_app::fake::{FakeLink, ManualClock};
use grayling_app::keys::MemoryKeyStore;
use grayling_app::link::{LinkEvent, Reply};
use grayling_app::run::{Config, Input, Looper};
use grayling_app::system::Event;
use grayling_ibus::harness::brain;
use grayling_ibus::hub::{self, Hub, IbusSystem, Out};
use grayling_ibus::keys::{KEY_TAB, RELEASE};
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WORDS: [(&str, &str); 2] = [("questions", " about"), ("tomorrow", " at")];

/// Whether `rest` completes the word the text ends with (the harness brain looks at the end of the text, not at word boundaries): the text
/// ends with the first `k` letters of a known word, and `rest` is what follows them, with or without the next word.
fn completes(text: &str, rest: &str) -> bool {
    WORDS.iter().any(|(w, n)| {
        (1..=w.len()).any(|k| text.ends_with(&w[..k]) && (rest == &w[k..] || rest == format!("{}{n}", &w[k..])) && !rest.is_empty())
    })
}

/// Whether `pre` (the pre-edit now) goes with `text` (the program's text).
fn valid_display(text: &str, pre: &str) -> bool {
    completes(text, pre)
}

/// Whether committing `c` after `text` is what Tab is for: it makes the word (and maybe the next).
fn valid_commit(text: &str, c: &str) -> bool {
    completes(text, c)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

struct World {
    hub: Arc<Hub>,
    looper: Looper,
    link: FakeLink,
    clock: Arc<ManualClock>,
    events: Receiver<Event>,
    links: Receiver<LinkEvent>,
    eid: u64,
    /// What the program holds, and the pre-edit it shows.
    text: String,
    pre: Option<String>,
    /// The texts the program sent (or will send), in the order it sent them.
    snaps: VecDeque<String>,
    answered: Vec<u64>,
    asked: usize,
    /// The engine's signals for a key and the program's handling of it are one step: the pre-edit is cut just before the letter goes in.
    in_key: bool,
    log: Vec<String>,
    _dir: tempfile::TempDir,
}

impl World {
    fn new() -> World {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let base = Instant::now();
        let c = clock.clone();
        let hub = Hub::with_clocks(
            hub::Config { suggest: hub::Suggest::Preedit, ..hub::Config::new(dir.path().join("desktop.json")) },
            Arc::new(move || base + Duration::from_millis(c.mono())),
            Arc::new(|| 1_796_040_000_000),
        );
        let link = FakeLink::new();
        link.clear_brain();
        let bag = Bag::new(dir.path().join("bag"), Box::new(MemoryKeyStore::new()), clock.clone()).shared();
        let mut looper = Looper::new(Config {
            system: Box::new(IbusSystem::new(hub.clone())),
            link: Box::new(link.clone()),
            clock: clock.clone(),
            settings: SettingsFile::open(dir.path().join("desktop.json")),
            bag,
            speech: grayling_app::plain_speech(),
        });
        let (etx, events) = mpsc::channel();
        let (ltx, links) = mpsc::channel();
        let ltx = Mutex::new(ltx);
        looper.begin(etx, Arc::new(move |e| drop(ltx.lock().unwrap().send(e)))).unwrap();
        let eid = hub.create_engine();
        hub.set_capabilities(eid, 0b11_1111);
        hub.focus_in(eid, "/ctx/1", "gtk3-im:firefox");
        let mut w = World {
            hub,
            looper,
            link,
            clock,
            events,
            links,
            eid,
            text: String::new(),
            pre: None,
            snaps: VecDeque::new(),
            answered: Vec::new(),
            asked: 0,
            in_key: false,
            log: Vec::new(),
            _dir: dir,
        };
        w.hub.set_surrounding(eid, "", 0, 0);
        w.hub.set_cursor_location(eid, 10, 10, 1, 16);
        w.settle();
        w
    }

    fn note(&mut self, s: impl Into<String>) {
        self.log.push(s.into());
    }

    fn pump(&mut self) {
        let n = self.link.asks().len();
        if n != self.asked {
            for (id, _, req, _) in self.link.asks().into_iter().skip(self.asked) {
                self.log.push(format!("ASK {id} for {:?} (keys passed {})", req.text, self.hub.keys_passed()));
            }
            self.asked = n;
        }
        loop {
            let mut any = false;
            while let Ok(e) = self.events.try_recv() {
                self.looper.handle(Input::System(e));
                any = true;
            }
            while let Ok(e) = self.links.try_recv() {
                self.looper.handle(Input::Link(e));
                any = true;
            }
            if !any {
                break;
            }
        }
    }

    /// Time passes, the loop does what is due.
    fn advance(&mut self, ms: u64) {
        let end = self.clock.mono() + ms;
        loop {
            self.pump();
            self.looper.poll();
            self.pump();
            let now = self.clock.mono();
            let next = self.looper.next_wake().unwrap_or(end).max(now + 1).min(end);
            if now >= end {
                break;
            }
            self.clock.set_mono(next);
            self.apply();
        }
        self.pump();
        self.looper.poll();
        self.pump();
        self.apply();
    }

    fn settle(&mut self) {
        self.advance(1);
    }

    /// What the engine sent reaches the program, in order.
    fn apply(&mut self) {
        for a in self.hub.take_outbox() {
            match a.out {
                Out::Preedit { text, .. } => {
                    let m = self.hub.read().map(|b| (b.before, b.editable));
                    self.note(format!("show {text:?} over {:?} hub reads {m:?} now={}", self.text, self.clock.mono()));
                    self.pre = Some(text);
                }
                Out::HidePreedit => {
                    self.note("hide");
                    self.pre = None
                }
                Out::Commit(c) => {
                    assert!(valid_commit(&self.text, &c), "committed {c:?} after {:?}\n{}", self.text, self.log.join("\n"));
                    self.note(format!("commit {c:?}"));
                    self.text.push_str(&c);
                }
                Out::Delete { offset, n } => {
                    assert!(offset < 0 && n as i32 + offset >= 0);
                    for _ in 0..n {
                        self.text.pop();
                    }
                }
                Out::Require { .. } => self.snaps.push_back(self.text.clone()),
                _ => {}
            }
            if !self.in_key {
                self.check("after a signal");
            }
        }
    }

    fn check(&self, when: &str) {
        if let Some(p) = &self.pre {
            assert!(valid_display(&self.text, p), "stale grey text {p:?} over {:?} ({when})\n{}", self.text, self.log.join("\n"));
        }
    }

    /// The program sends the texts it has queued, in order.
    fn deliver(&mut self, n: usize) {
        for _ in 0..n {
            let Some(t) = self.snaps.pop_front() else { break };
            let c = t.chars().count() as u32;
            self.note(format!("S {t:?}"));
            self.hub.set_surrounding(self.eid, &t, c, c);
            self.pump();
        }
    }

    /// A key: GTK sends its text (as it is before the key), then the key; the program types it when the engine lets it go.
    fn key(&mut self, keyval: u32) {
        self.snaps.push_back(self.text.clone());
        let n = self.snaps.len();
        self.deliver(n);
        let before = self.text.clone();
        self.in_key = true;
        let handled = self.hub.process_key(self.eid, keyval, 38, 0);
        self.apply();
        self.hub.process_key(self.eid, keyval, 38, RELEASE);
        self.note(format!("key {keyval:#x} handled={handled} over {before:?} grey={:?}", self.pre));
        if !handled {
            match keyval {
                0xff08 => {
                    self.text.pop();
                }
                KEY_TAB => {}
                k => self.text.push(char::from_u32(k).unwrap()),
            }
        }
        self.in_key = false;
        self.check("after a key");
        self.pump();
    }

    fn answer_one(&mut self, which: u64) {
        let open: Vec<_> = self.link.asks().into_iter().filter(|(id, ..)| !self.answered.contains(id)).collect();
        if open.is_empty() {
            return;
        }
        let (id, _, req, _) = open[(which % open.len() as u64) as usize].clone();
        self.answered.push(id);
        self.note(format!("answer {id} for {:?} (keys passed now {})", req.text, self.hub.keys_passed()));
        match brain(&req) {
            Reply::Answer(a) => self.link.answer(id, *a),
            Reply::None(w) => self.link.answer_none(id, w),
        }
        self.pump();
        self.looper.poll();
        self.pump();
        self.apply();
        self.check("after an answer");
    }
}

fn run(seed: u64, steps: usize) {
    let mut w = World::new();
    let mut r = Rng(seed * 2_654_435_761 + 88172645463325252);
    // What is typed is mostly the beginning of a known word.
    let script: Vec<char> = "questions about tomorrow at questions".chars().collect();
    let mut at = 0usize;
    for _ in 0..steps {
        match r.below(100) {
            0..=44 => {
                let c = if r.below(10) < 8 { script[at % script.len()] } else { ['x', 'z', 'e', 't', 'q'][r.below(5) as usize] };
                at += 1;
                w.key(c as u32);
            }
            45..=52 => {
                w.key(0xff08);
                at = at.saturating_sub(1);
            }
            53..=60 => w.snaps.push_back(w.text.clone()),
            61..=70 => {
                let n = r.below(3) as usize + 1;
                w.deliver(n);
            }
            71..=84 => {
                let k = r.next();
                w.answer_one(k);
            }
            85..=87 => {
                // The program drops its pre-edit and says so (Firefox does when a letter is typed through it).
                w.pre = None;
                w.hub.reset(w.eid);
                w.pump();
                w.apply();
            }
            88..=89 => {
                // Tab: the program types a tab when the engine lets it go; the engine commits the word when it takes it.
                w.key(KEY_TAB);
            }
            _ => {
                let ms = [0, 1, 2, 4, 8, 8, 12, 30, 150][r.below(9) as usize];
                w.advance(ms);
            }
        }
        w.advance(r.below(3));
        w.check("end of step");
    }
    // Let everything settle: nothing stale comes later either.
    for _ in 0..40 {
        w.deliver(1);
        w.answer_one(0);
        w.advance(10);
    }
    w.check("at the end");
}

#[test]
fn nothing_stale_is_ever_shown_or_taken_with_keys_text_and_answers_in_any_order() {
    for seed in 1..=300 {
        run(seed, 160);
    }
}
