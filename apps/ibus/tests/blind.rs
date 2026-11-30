//! A program that tells no text: the property test of the text the engine puts together from its keys (Chrome, Electron).
//!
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
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WORDS: [(&str, &str); 2] = [("questions", " about"), ("tomorrow", " at")];

/// The word the text before the caret ends with, when it begins at a boundary (or the text's start).
fn token_before(before: &[char]) -> String {
    before.iter().rev().take_while(|c| c.is_alphabetic()).collect::<Vec<_>>().into_iter().rev().collect()
}

/// What shows (or is typed) completes a word the program's text really has the beginning of at the caret: the token before it is a prefix of a known word.
fn completes(before: &[char], rest: &str) -> bool {
    let token = token_before(before);
    !token.is_empty()
        && WORDS.iter().any(|(w, n)| {
            w.starts_with(&token) && (rest == &w[token.len()..] || rest == format!("{}{n}", &w[token.len()..])) && !rest.is_empty()
        })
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
    /// What the program holds and where its caret is (it sends none of it), and the pre-edit it shows.
    text: Vec<char>,
    caret: usize,
    pre: Option<String>,
    answered: Vec<u64>,
    log: Vec<String>,
    in_key: bool,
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
        // No surrounding-text capability: the program tells no text.
        hub.set_capabilities(eid, 0b01_1001);
        hub.focus_in(eid, "/ctx/1", "gtk3-im:google-chrome");
        hub.set_cursor_location(eid, 10, 10, 1, 16);
        let mut w = World {
            hub,
            looper,
            link,
            clock,
            events,
            links,
            eid,
            text: Vec::new(),
            caret: 0,
            pre: None,
            answered: Vec::new(),
            log: Vec::new(),
            in_key: false,
            _dir: dir,
        };
        w.settle();
        w
    }

    fn before(&self) -> Vec<char> {
        self.text[..self.caret].to_vec()
    }

    fn note(&mut self, s: impl Into<String>) {
        self.log.push(s.into());
    }

    fn pump(&mut self) {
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

    fn apply(&mut self) {
        for a in self.hub.take_outbox() {
            match a.out {
                Out::Preedit { text, .. } => {
                    self.note(format!("show {text:?} over {:?}", self.before().iter().collect::<String>()));
                    self.pre = Some(text);
                }
                Out::HidePreedit => {
                    self.note("hide");
                    self.pre = None;
                }
                Out::Commit(c) => {
                    let before = self.before();
                    assert!(
                        completes(&before, &c),
                        "committed {c:?} after {:?}\n{}",
                        before.iter().collect::<String>(),
                        self.log.join("\n")
                    );
                    self.note(format!("commit {c:?}"));
                    for ch in c.chars() {
                        self.text.insert(self.caret, ch);
                        self.caret += 1;
                    }
                }
                Out::Delete { .. } => panic!("nothing is deleted in a box whose text is put together\n{}", self.log.join("\n")),
                _ => {}
            }
            if !self.in_key {
                self.check("after a signal");
            }
        }
    }

    fn check(&self, when: &str) {
        if let Some(p) = &self.pre {
            assert!(
                completes(&self.before(), p),
                "grey text {p:?} over {:?} ({when})\n{}",
                self.before().iter().collect::<String>(),
                self.log.join("\n")
            );
        }
    }

    /// A key the program handles as a text box does (the engine lets it go): a letter is typed at the caret, BackSpace, the arrows, Return and Delete.
    fn key(&mut self, keyval: u32, state: u32) {
        let before = self.before().iter().collect::<String>();
        self.in_key = true;
        let handled = self.hub.process_key(self.eid, keyval, 38, state);
        self.apply();
        self.hub.process_key(self.eid, keyval, 38, state | RELEASE);
        self.note(format!("key {keyval:#x} state {state:#x} handled={handled} over {before:?} grey={:?}", self.pre));
        if !handled {
            match keyval {
                0xff08 => {
                    if self.caret > 0 {
                        self.caret -= 1;
                        self.text.remove(self.caret);
                    }
                }
                0xffff => {
                    if self.caret < self.text.len() {
                        self.text.remove(self.caret);
                    }
                }
                0xff51 => self.caret = self.caret.saturating_sub(1),
                0xff53 => self.caret = (self.caret + 1).min(self.text.len()),
                0xff50 => self.caret = 0,
                0xff57 => self.caret = self.text.len(),
                0xff0d => {
                    self.text.insert(self.caret, '\n');
                    self.caret += 1;
                }
                KEY_TAB | 0xff1b => {}
                k if state & 4 != 0 => {
                    // Ctrl+V: a paste of something unknown.
                    let _ = k;
                    for ch in "zz qq".chars() {
                        self.text.insert(self.caret, ch);
                        self.caret += 1;
                    }
                }
                k => {
                    self.text.insert(self.caret, char::from_u32(k).unwrap());
                    self.caret += 1;
                }
            }
        }
        self.in_key = false;
        self.check("after a key");
        self.pump();
    }

    /// A click: the caret is somewhere in the text, and the toolkit says Reset.
    fn click(&mut self, at: u64) {
        self.caret = if self.text.is_empty() { 0 } else { (at as usize) % (self.text.len() + 1) };
        self.pre = None;
        // (a click comes a moment after the last key: a Reset right after a key is the toolkit's own, not a click)
        self.advance(400);
        self.hub.reset(self.eid);
        self.hub.set_cursor_location(self.eid, 10 + self.caret as i32 * 8, 10, 1, 16);
        self.pump();
        self.apply();
        self.note(format!("click at {}", self.caret));
    }

    fn answer_one(&mut self, which: u64) {
        let open: Vec<_> = self.link.asks().into_iter().filter(|(id, ..)| !self.answered.contains(id)).collect();
        if open.is_empty() {
            return;
        }
        let (id, _, req, o) = open[(which % open.len() as u64) as usize].clone();
        assert!(o.partial, "a text put together is asked about as partial");
        assert!(!o.fix_typos, "no fixing where nothing can be deleted");
        self.answered.push(id);
        self.note(format!("answer {id} for {:?}", req.text));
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
    let script: Vec<char> = "questions about tomorrow at questions".chars().collect();
    let mut at = 0usize;
    let mut shown_ever = false;
    for _ in 0..steps {
        match r.below(100) {
            0..=44 => {
                let c = if r.below(10) < 8 { script[at % script.len()] } else { ['x', 'z', 'e', 't', 'q', ' '][r.below(6) as usize] };
                at += 1;
                w.key(c as u32, 0);
            }
            45..=52 => w.key(0xff08, 0),
            53..=57 => w.click(r.next()),
            58..=62 => {
                let k = [0xff51u32, 0xff53, 0xff50, 0xff57, 0xffff, 0xff0d, 0xff1b][r.below(7) as usize];
                w.key(k, 0);
            }
            63..=65 => w.key('v' as u32, 4),
            66..=80 => {
                let k = r.next();
                w.answer_one(k);
            }
            81..=88 => w.key(KEY_TAB, 0),
            _ => {
                let ms = [0, 1, 2, 4, 8, 8, 12, 30, 150][r.below(9) as usize];
                w.advance(ms);
            }
        }
        shown_ever |= w.pre.is_some();
        w.advance(r.below(3));
        w.check("end of step");
    }
    for _ in 0..40 {
        w.answer_one(0);
        w.advance(10);
    }
    w.check("at the end");
    let _ = shown_ever;
}

#[test]
fn nothing_wrong_is_shown_or_taken_in_a_box_whose_text_the_engine_puts_together() {
    for seed in 1..=300 {
        run(seed, 160);
    }
}

#[test]
fn it_does_show_where_a_word_is_known_from_its_first_letter() {
    let mut w = World::new();
    // At the focus nothing is known: the first letters may stand inside a word.
    for c in "ques".chars() {
        w.key(c as u32, 0);
        w.advance(100);
    }
    let asked = w.link.asks().len();
    assert_eq!(asked, 0, "nothing is asked before a word is known from its first letter\n{}", w.log.join("\n"));
    // After a space the word is known.
    for c in " ques".chars() {
        w.key(c as u32, 0);
        w.advance(100);
    }
    for _ in 0..8 {
        w.advance(200);
        w.answer_one(0);
    }
    let (_, _, req, o) = w.link.last_ask().expect("asked");
    assert_eq!(req.text, "ques ques");
    assert!(o.partial && !o.fix_typos);
    assert_eq!(w.pre.as_deref(), Some("tions about"), "{}", w.log.join("\n"));
    // Tab takes it once.
    w.key(KEY_TAB, 0);
    w.advance(100);
    assert_eq!(w.text.iter().collect::<String>(), "ques questions");
}
