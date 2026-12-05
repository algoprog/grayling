//! A fake system and a fake link, for the tests of this crate and of other people's: a text box with a caret that one can type into,
//! programs, claims, secure boxes, hung reads, and a host that dies and comes back. [`Rig`] ties them to a [`Looper`] on a manual clock, so
//! that a test types letters and moves time without sleeping.

use crate::bag::{Bag, SharedBag};
use crate::clock::{Clock, Millis};
use crate::keys::MemoryKeyStore;
use crate::link::{AskOptions, ClaimedApp, CorrectAsk, CorrectReply, Link, LinkEvent, LinkSink, NoAnswer, NoCorrection, Reply, TextsReply};
use crate::run::{Config, Input, Looper, plain_speech};
use crate::settings::SettingsFile;
use crate::system::{App, BoxState, Event, Key, Rect, Shown, System};
use grayling_typing::types::{Answer, Counts, Judged, Request, State};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A clock that moves when told.
#[derive(Debug, Default)]
pub struct ManualClock {
    mono: AtomicU64,
    wall: AtomicU64,
}

impl ManualClock {
    pub fn new() -> ManualClock {
        // 2026-11-29 12:00:00 UTC
        ManualClock { mono: AtomicU64::new(1_000), wall: AtomicU64::new(1_796_040_000_000) }
    }

    pub fn advance(&self, ms: u64) {
        self.mono.fetch_add(ms, Ordering::SeqCst);
        self.wall.fetch_add(ms, Ordering::SeqCst);
    }

    pub fn set_mono(&self, ms: u64) {
        let old = self.mono.swap(ms, Ordering::SeqCst);
        self.wall.fetch_add(ms.saturating_sub(old), Ordering::SeqCst);
    }

    pub fn set_wall(&self, ms: u64) {
        self.wall.store(ms, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn mono(&self) -> Millis {
        self.mono.load(Ordering::SeqCst)
    }

    fn wall(&self) -> u64 {
        self.wall.load(Ordering::SeqCst)
    }
}

// ---- the system ----

/// What the fake system is, and what was done to it.
pub struct FakeInner {
    pub app: App,
    pub id: u64,
    /// The text of the box, and the caret and the end of the selection in it (byte offsets).
    pub text: String,
    pub caret: usize,
    pub sel_end: usize,
    pub has_box: bool,
    /// How far the box is moved on the screen (the caret's rectangle moves with it).
    pub x_shift: f64,
    /// The program does not say where the caret is.
    pub caret_unreadable: bool,
    /// The system draws a chip at the box when the caret cannot be read (`System::draws_without_caret`).
    pub anchors_at_box: bool,
    /// What `System::wanted` was told, in order.
    pub wanted: Vec<bool>,
    pub text_around: Vec<bool>,
    pub secure: bool,
    pub editable: bool,
    pub composing: bool,
    pub classes: Vec<String>,
    pub title: String,
    /// The text shown around the box (`BoxState::around`).
    pub around: Option<String>,
    pub permission: bool,
    /// What a read costs on the clock, in ms (the fake's clock moves inside it), and whether it still answers.
    pub read_cost_ms: u64,
    pub read_answers: bool,
    /// A read that does not answer says that the program did not answer in time (`System::unanswered`).
    pub read_unanswered: bool,
    pub tx: Option<Sender<Event>>,
    clock: Option<Arc<ManualClock>>,
    // What was done to it.
    pub reads: u64,
    pub shows: Vec<Shown>,
    pub armed: Vec<Key>,
    pub arms: Vec<Vec<Key>>,
    pub inserted: Vec<String>,
    pub replaced: Vec<(usize, usize, String)>,
    pub passed: Vec<Key>,
    pub asked_permission: u32,
    pub stopped: bool,
    pub replace_fails: bool,
    /// A screen reader runs (what `System::screen_reader` says), how often it was asked, and what it was told to say.
    pub screen_reader: bool,
    pub screen_reader_asks: u64,
    pub announced: Vec<String>,
    /// The counter of [`System::key_serial`]: a test moves it to say that a key was passed on.
    pub key_serial: u64,
    /// What `System::partial` and `System::fixes` say.
    pub partial: bool,
    pub fixes: bool,
    /// The shortcut of Improve as the loop holds it (None: not held), and every change of it in order.
    pub chord: Option<crate::chord::Chord>,
    pub chords: Vec<Option<crate::chord::Chord>>,
}

/// A system with one text box. Clones are the same system: the loop owns one, the test another.
#[derive(Clone)]
pub struct FakeSystem(pub Arc<Mutex<FakeInner>>);

impl Default for FakeSystem {
    fn default() -> Self {
        FakeSystem::new()
    }
}

fn caret_rect(chars: usize) -> Rect {
    Rect::new(10.0 + 8.0 * chars as f64, 100.0, 1.0, 16.0)
}

impl FakeSystem {
    pub fn new() -> FakeSystem {
        FakeSystem(Arc::new(Mutex::new(FakeInner {
            app: App::bundle("com.apple.TextEdit", "TextEdit"),
            id: 1,
            text: String::new(),
            caret: 0,
            sel_end: 0,
            has_box: true,
            x_shift: 0.0,
            caret_unreadable: false,
            anchors_at_box: false,
            wanted: Vec::new(),
            text_around: Vec::new(),
            secure: false,
            editable: true,
            composing: false,
            classes: Vec::new(),
            title: String::new(),
            around: None,
            permission: true,
            read_cost_ms: 0,
            read_answers: true,
            read_unanswered: false,
            tx: None,
            clock: None,
            reads: 0,
            shows: Vec::new(),
            armed: Vec::new(),
            arms: Vec::new(),
            inserted: Vec::new(),
            replaced: Vec::new(),
            passed: Vec::new(),
            asked_permission: 0,
            stopped: false,
            replace_fails: false,
            screen_reader: false,
            screen_reader_asks: 0,
            announced: Vec::new(),
            key_serial: 0,
            partial: false,
            fixes: true,
            chord: None,
            chords: Vec::new(),
        })))
    }

    fn with<R>(&self, f: impl FnOnce(&mut FakeInner) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }

    fn send(&self, e: Event) {
        let tx = self.with(|s| s.tx.clone());
        if let Some(tx) = tx {
            let _ = tx.send(e);
        }
    }

    /// The clock that a slow read moves.
    pub fn use_clock(&self, c: Arc<ManualClock>) {
        self.with(|s| s.clock = Some(c));
    }

    // ---- the person

    /// The focus goes to a box of `app` with `text` in it and the caret at its end. Sends `Focus`.
    pub fn focus(&self, app: App, id: u64, text: &str) {
        self.with(|s| {
            s.app = app;
            s.id = id;
            s.text = text.to_string();
            s.caret = s.text.len();
            s.sel_end = s.caret;
            s.has_box = true;
            s.secure = false;
            s.editable = true;
            s.composing = false;
            s.classes.clear();
            s.title.clear();
            s.around = None;
        });
        self.send(Event::Focus);
    }

    /// Types one character at the caret (over a selection, if any). Sends `Changed`.
    pub fn type_char(&self, c: char) {
        self.with(|s| {
            let (a, b) = (s.caret.min(s.sel_end), s.caret.max(s.sel_end));
            s.text.replace_range(a..b, &c.to_string());
            s.caret = a + c.len_utf8();
            s.sel_end = s.caret;
        });
        self.send(Event::Changed);
    }

    /// Types a string, a character at a time: one `Changed` for each.
    pub fn type_str(&self, t: &str) {
        for c in t.chars() {
            self.type_char(c);
        }
    }

    /// Pastes: all at once, one `Changed`.
    pub fn paste(&self, t: &str) {
        self.with(|s| {
            let (a, b) = (s.caret.min(s.sel_end), s.caret.max(s.sel_end));
            s.text.replace_range(a..b, t);
            s.caret = a + t.len();
            s.sel_end = s.caret;
        });
        self.send(Event::Changed);
    }

    pub fn backspace(&self) {
        self.with(|s| {
            if s.caret > 0 {
                let c = s.text[..s.caret].chars().next_back().unwrap();
                let at = s.caret - c.len_utf8();
                s.text.replace_range(at..s.caret, "");
                s.caret = at;
                s.sel_end = at;
            }
        });
        self.send(Event::Changed);
    }

    /// Moves the caret to a byte offset. Sends `Changed` (a selection change is a change).
    pub fn set_caret(&self, at: usize) {
        self.with(|s| {
            s.caret = at.min(s.text.len());
            s.sel_end = s.caret;
        });
        self.send(Event::Changed);
    }

    /// Selects the bytes `a..b`.
    pub fn select(&self, a: usize, b: usize) {
        self.with(|s| {
            s.caret = a;
            s.sel_end = b;
        });
        self.send(Event::Changed);
    }

    /// The window moved: the caret is somewhere else on the screen. Sends `Moved`.
    pub fn scroll(&self) {
        self.send(Event::Moved);
    }

    /// The program stops saying where the caret is (or says again).
    pub fn set_anchors_at_box(&self, v: bool) {
        self.with(|s| s.anchors_at_box = v);
    }

    pub fn set_caret_unreadable(&self, v: bool) {
        self.with(|s| s.caret_unreadable = v);
    }

    /// The box moves `dx` on the screen, and no event says so (the loop finds out by reading the caret again).
    pub fn shift_silently(&self, dx: f64) {
        self.with(|s| s.x_shift += dx);
    }

    /// The focus left every box. Sends `Blur`.
    pub fn blur(&self) {
        self.with(|s| s.has_box = false);
        self.send(Event::Blur);
    }

    pub fn sleep(&self) {
        self.send(Event::Sleep);
    }

    /// A screen reader starts or ends. The loop finds out at the next `Focus` or within 2 s.
    pub fn set_screen_reader(&self, v: bool) {
        self.with(|s| s.screen_reader = v);
    }

    /// The focus event of a window that was already in front: the same box, nothing changed (the loop asks for a screen reader then).
    pub fn refocus(&self) {
        self.send(Event::Focus);
    }

    pub fn set_permission(&self, p: bool) {
        self.with(|s| s.permission = p);
        self.send(Event::Permission(p));
    }

    /// A key pressed: when it is held as a hotkey the system swallows it and the loop is told; else the program gets it (Tab types a tab,
    /// → moves the caret, Esc does nothing).
    pub fn press(&self, k: Key) {
        let held = self.with(|s| s.armed.contains(&k));
        if held {
            self.send(Event::Key(k));
        } else {
            self.program_gets(k);
        }
    }

    fn program_gets(&self, k: Key) {
        match k {
            Key::Tab => self.type_char('\t'),
            Key::Right => {
                let c = self.with(|s| s.text[s.caret..].chars().next().map_or(0, char::len_utf8));
                self.with(|s| {
                    s.caret += c;
                    s.sel_end = s.caret;
                });
                self.send(Event::Changed);
            }
            Key::Escape | Key::CtrlSpace => {}
        }
    }

    // ---- the program's state

    pub fn set_secure(&self, v: bool) {
        self.with(|s| s.secure = v);
        self.send(Event::Changed);
    }

    pub fn set_composing(&self, v: bool) {
        self.with(|s| s.composing = v);
        self.send(Event::Changed);
    }

    pub fn set_editable(&self, v: bool) {
        self.with(|s| s.editable = v);
    }

    pub fn set_classes(&self, c: &[&str]) {
        self.with(|s| s.classes = c.iter().map(|x| x.to_string()).collect());
    }

    /// The text shown around the box, as the system reads it (None: it cannot say).
    pub fn set_around(&self, t: Option<&str>) {
        self.with(|s| s.around = t.map(str::to_string));
    }

    pub fn set_title(&self, t: &str) {
        self.with(|s| s.title = t.to_string());
    }

    /// A program that hangs: every read costs `ms` on the clock, and answers only when `answers`.
    pub fn hang(&self, ms: u64, answers: bool) {
        self.with(|s| {
            s.read_cost_ms = ms;
            s.read_answers = answers;
            s.read_unanswered = false;
        });
    }

    /// A program too busy to answer: every read costs `ms` on the clock and gives nothing, and the system says it was not answered.
    pub fn busy(&self, ms: u64) {
        self.with(|s| {
            s.read_cost_ms = ms;
            s.read_answers = false;
            s.read_unanswered = true;
        });
    }

    pub fn unhang(&self) {
        self.hang(0, true);
    }

    // ---- what was done

    pub fn text(&self) -> String {
        self.with(|s| s.text.clone())
    }

    pub fn caret(&self) -> usize {
        self.with(|s| s.caret)
    }

    /// The hotkeys held now.
    pub fn armed(&self) -> Vec<Key> {
        self.with(|s| s.armed.clone())
    }

    /// What shows now (the last `show`).
    pub fn shown(&self) -> Shown {
        self.with(|s| s.shows.last().cloned().unwrap_or_default())
    }

    pub fn show_count(&self) -> usize {
        self.with(|s| s.shows.len())
    }

    pub fn reads(&self) -> u64 {
        self.with(|s| s.reads)
    }

    pub fn inserted(&self) -> Vec<String> {
        self.with(|s| s.inserted.clone())
    }

    pub fn replaced(&self) -> Vec<(usize, usize, String)> {
        self.with(|s| s.replaced.clone())
    }

    pub fn passed(&self) -> Vec<Key> {
        self.with(|s| s.passed.clone())
    }

    /// A key that changes the text was passed on to the program (and the text has not changed yet in what the system reads).
    pub fn pass_key_on(&self) {
        self.with(|s| s.key_serial += 1);
    }

    /// The text the system reads is partial (put together from keys), or fixes cannot be done in the box.
    pub fn set_partial(&self, partial: bool, fixes: bool) {
        self.with(|s| {
            s.partial = partial;
            s.fixes = fixes;
        });
    }

    /// The shortcut of Improve as the loop holds it now, and every change of it.
    pub fn chord(&self) -> Option<crate::chord::Chord> {
        self.with(|s| s.chord.clone())
    }

    pub fn chords(&self) -> Vec<Option<crate::chord::Chord>> {
        self.with(|s| s.chords.clone())
    }

    /// The person presses the shortcut of Improve (only when the loop holds it).
    pub fn press_improve(&self) {
        if self.with(|s| s.chord.is_some()) {
            self.send(Event::Improve);
        }
    }

    pub fn wanted(&self) -> Vec<bool> {
        self.with(|s| s.wanted.clone())
    }

    /// What the loop said of the text around the box, in order.
    pub fn text_around(&self) -> Vec<bool> {
        self.with(|s| s.text_around.clone())
    }

    pub fn stopped(&self) -> bool {
        self.with(|s| s.stopped)
    }

    /// What the screen reader was told to say, in order.
    pub fn announced(&self) -> Vec<String> {
        self.with(|s| s.announced.clone())
    }

    /// How often the system was asked whether a screen reader runs.
    pub fn screen_reader_asks(&self) -> u64 {
        self.with(|s| s.screen_reader_asks)
    }
}

impl System for FakeSystem {
    fn start(&mut self, events: Sender<Event>) -> Result<(), String> {
        self.with(|s| s.tx = Some(events));
        Ok(())
    }

    fn unanswered(&self) -> bool {
        self.with(|s| s.read_unanswered)
    }

    fn read(&mut self) -> Option<BoxState> {
        self.with(|s| {
            s.reads += 1;
            if s.read_cost_ms > 0
                && let Some(c) = &s.clock
            {
                c.advance(s.read_cost_ms);
            }
            if !s.has_box || !s.read_answers {
                return None;
            }
            let (a, b) = (s.caret.min(s.sel_end), s.caret.max(s.sel_end));
            let chars_before = s.text[..a].chars().count();
            let mut bs = BoxState::new(s.app.clone(), s.id, "", "");
            bs.before = s.text[..a].chars().rev().take(2000).collect::<Vec<_>>().into_iter().rev().collect();
            bs.picked = s.text[a..b].to_string();
            bs.after = s.text[b..].chars().take(300).collect();
            bs.composing = s.composing;
            bs.secure = s.secure;
            bs.editable = s.editable;
            bs.classes = s.classes.clone();
            bs.title = s.title.clone();
            bs.around = s.around.clone();
            let mut c = caret_rect(chars_before);
            c.x += s.x_shift;
            bs.caret = (!s.caret_unreadable).then_some(c);
            Some(bs)
        })
    }

    fn read_limit(&self) -> Duration {
        Duration::from_millis(250)
    }

    fn draws_without_caret(&self) -> bool {
        self.with(|s| s.anchors_at_box)
    }

    fn key_serial(&self) -> u64 {
        self.with(|s| s.key_serial)
    }

    fn partial(&self) -> bool {
        self.with(|s| s.partial)
    }

    fn fixes(&self) -> bool {
        self.with(|s| s.fixes)
    }

    fn wanted(&mut self, on: bool) {
        self.with(|s| s.wanted.push(on));
    }

    fn text_around(&mut self, on: bool) {
        self.with(|s| s.text_around.push(on));
    }

    fn insert(&mut self, text: &str) -> bool {
        self.with(|s| {
            s.inserted.push(text.to_string());
            let (a, b) = (s.caret.min(s.sel_end), s.caret.max(s.sel_end));
            s.text.replace_range(a..b, text);
            s.caret = a + text.len();
            s.sel_end = s.caret;
        });
        self.send(Event::Changed);
        true
    }

    fn replace(&mut self, b: &BoxState, start: usize, end: usize, word: &str) -> bool {
        let ok = self.with(|s| {
            s.replaced.push((start, end, word.to_string()));
            if s.replace_fails {
                return false;
            }
            // The offsets are in before + picked + after of the box as it was read: the text of the fake, from the window's beginning.
            let window_start = s.text.len() - (b.before.len() + b.picked.len() + b.after.len());
            let (a, z) = (window_start + start, window_start + end);
            if z > s.text.len() || !s.text.is_char_boundary(a) || !s.text.is_char_boundary(z) {
                return false;
            }
            let after_len = s.text.len() - s.caret.max(s.sel_end);
            s.text.replace_range(a..z, word);
            // The caret keeps its place in relation to the text after it.
            s.caret = s.text.len() - after_len;
            s.sel_end = s.caret;
            true
        });
        if ok {
            self.send(Event::Changed);
        }
        ok
    }

    fn show(&mut self, v: &Shown) {
        self.with(|s| s.shows.push(v.clone()));
    }

    fn improve_chord(&mut self, chord: Option<&crate::chord::Chord>) {
        self.with(|s| {
            s.chord = chord.cloned();
            s.chords.push(chord.cloned());
        });
    }

    fn arm(&mut self, keys: &[Key]) {
        self.with(|s| {
            s.armed = keys.to_vec();
            s.arms.push(keys.to_vec());
        });
    }

    fn pass(&mut self, key: Key) {
        self.with(|s| s.passed.push(key));
        // What the program does with it (the system released its hotkey while it typed).
        self.program_gets(key);
    }

    fn permission(&self) -> bool {
        self.with(|s| s.permission)
    }

    fn ask_permission(&mut self) {
        self.with(|s| s.asked_permission += 1);
    }

    fn stop(&mut self) {
        self.with(|s| s.stopped = true);
    }

    fn screen_reader(&self) -> bool {
        self.with(|s| {
            s.screen_reader_asks += 1;
            s.screen_reader
        })
    }

    fn announce(&mut self, text: &str) {
        self.with(|s| s.announced.push(text.to_string()));
    }
}

// ---- the link ----

/// What answers requests at once.
pub type Brain = Arc<dyn Fn(&Request) -> Reply + Send + Sync>;

/// What the fake link was asked, and how it answers.
pub struct LinkInner {
    pub sink: Option<LinkSink>,
    pub asks: Vec<(u64, u64, Request, AskOptions)>,
    pub cancels: Vec<u64>,
    pub warms: u32,
    pub counts: Vec<Counts>,
    pub judged: Vec<Judged>,
    pub kept: Vec<String>,
    pub provides: Vec<(bool, u64)>,
    pub texts_replies: Vec<TextsReply>,
    pub stopped: bool,
    pub host_up: bool,
    /// The requests no answer was given to yet, with their tabs.
    pub open: Vec<(u64, u64)>,
    /// Answers asks at once with what this says (None: the test answers).
    pub brain: Option<Brain>,
    /// The corrections asked for (id, box, what), the ones not answered yet, and what answers them at once (None: the test answers).
    pub corrections: Vec<(u64, u64, CorrectAsk)>,
    pub open_corrections: Vec<u64>,
    pub correct_brain: Option<CorrectBrain>,
}

/// What answers corrections at once.
pub type CorrectBrain = Arc<dyn Fn(&CorrectAsk) -> CorrectReply + Send + Sync>;

/// A link to no host: the test says what the host says. Clones are the same link.
#[derive(Clone)]
pub struct FakeLink(pub Arc<Mutex<LinkInner>>);

impl Default for FakeLink {
    fn default() -> Self {
        FakeLink::new()
    }
}

impl FakeLink {
    pub fn new() -> FakeLink {
        FakeLink(Arc::new(Mutex::new(LinkInner {
            sink: None,
            asks: Vec::new(),
            cancels: Vec::new(),
            warms: 0,
            counts: Vec::new(),
            judged: Vec::new(),
            kept: Vec::new(),
            provides: Vec::new(),
            texts_replies: Vec::new(),
            stopped: false,
            host_up: true,
            open: Vec::new(),
            brain: None,
            corrections: Vec::new(),
            open_corrections: Vec::new(),
            correct_brain: None,
        })))
    }

    fn with<R>(&self, f: impl FnOnce(&mut LinkInner) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }

    fn tell(&self, e: LinkEvent) {
        if let LinkEvent::Answer { id, .. } = &e {
            self.with(|l| l.open.retain(|(i, _)| i != id));
        }
        let sink = self.with(|l| l.sink.clone());
        if let Some(s) = sink {
            s(e);
        }
    }

    /// The host answers a request.
    pub fn answer(&self, id: u64, a: Answer) {
        self.tell(LinkEvent::Answer { id, reply: Reply::Answer(Box::new(a)) });
    }

    pub fn answer_none(&self, id: u64, why: NoAnswer) {
        self.tell(LinkEvent::Answer { id, reply: Reply::None(why) });
    }

    /// Answers every request at once with `f`'s answer.
    pub fn set_brain(&self, f: impl Fn(&Request) -> Reply + Send + Sync + 'static) {
        self.with(|l| l.brain = Some(Arc::new(f)));
    }

    /// The host has nothing to say to any request (`dropped`) until [`FakeLink::clear_brain`].
    pub fn quiet(&self) {
        self.set_brain(|_| Reply::None(NoAnswer::Dropped));
    }

    /// Requests wait for the test to answer them again.
    pub fn clear_brain(&self) {
        self.with(|l| l.brain = None);
    }

    /// Answers every correction at once with `f`'s answer (as the engine host's scripted brain does).
    pub fn set_correct_brain(&self, f: impl Fn(&CorrectAsk) -> CorrectReply + Send + Sync + 'static) {
        self.with(|l| l.correct_brain = Some(Arc::new(f)));
    }

    /// Corrections wait for the test to answer them again.
    pub fn clear_correct_brain(&self) {
        self.with(|l| l.correct_brain = None);
    }

    /// The host answers a correction.
    pub fn corrected(&self, id: u64, reply: CorrectReply) {
        self.with(|l| l.open_corrections.retain(|i| *i != id));
        let sink = self.with(|l| l.sink.clone());
        if let Some(s) = sink {
            s(LinkEvent::Corrected { id, reply });
        }
    }

    /// The corrections asked for so far.
    pub fn corrections(&self) -> Vec<(u64, u64, CorrectAsk)> {
        self.with(|l| l.corrections.clone())
    }

    pub fn last_correction(&self) -> Option<(u64, u64, CorrectAsk)> {
        self.with(|l| l.corrections.last().cloned())
    }

    pub fn set_state(&self, s: State) {
        self.tell(LinkEvent::State(s));
    }

    pub fn set_claims(&self, apps: Vec<ClaimedApp>) {
        self.tell(LinkEvent::Claims(apps));
    }

    /// The host died (false) or came back (true).
    pub fn host(&self, up: bool) {
        self.with(|l| l.host_up = up);
        self.tell(LinkEvent::Host(up));
    }

    pub fn texts(&self, ev: crate::link::TextsEvent) {
        self.tell(LinkEvent::Texts(ev));
    }

    pub fn asks(&self) -> Vec<(u64, u64, Request, AskOptions)> {
        self.with(|l| l.asks.clone())
    }

    pub fn last_ask(&self) -> Option<(u64, u64, Request, AskOptions)> {
        self.with(|l| l.asks.last().cloned())
    }

    pub fn cancels(&self) -> Vec<u64> {
        self.with(|l| l.cancels.clone())
    }

    pub fn counts(&self) -> Counts {
        self.with(|l| l.counts.iter().fold(Counts::default(), |a, c| grayling_typing::logic::add_counts(&a, c)))
    }

    pub fn count_batches(&self) -> usize {
        self.with(|l| l.counts.len())
    }

    pub fn kept(&self) -> Vec<String> {
        self.with(|l| l.kept.clone())
    }

    pub fn provides(&self) -> Vec<(bool, u64)> {
        self.with(|l| l.provides.clone())
    }

    pub fn warms(&self) -> u32 {
        self.with(|l| l.warms)
    }

    pub fn texts_replies(&self) -> Vec<TextsReply> {
        self.with(|l| l.texts_replies.clone())
    }
}

impl Link for FakeLink {
    fn start(&mut self, sink: LinkSink) {
        self.with(|l| l.sink = Some(sink.clone()));
        sink(LinkEvent::Host(true));
        sink(LinkEvent::State(State::Ready));
    }

    fn ask(&mut self, id: u64, tab: u64, request: &Request, opts: &AskOptions) {
        // As the host does: a newer request of the tab drops the one before it.
        let dropped: Vec<u64> = self.with(|l| l.open.iter().filter(|(_, t)| *t == tab).map(|(i, _)| *i).collect());
        for d in dropped {
            self.answer_none(d, NoAnswer::Dropped);
        }
        let brain = self.with(|l| {
            l.asks.push((id, tab, request.clone(), *opts));
            l.open.push((id, tab));
            l.brain.clone()
        });
        if let Some(b) = brain {
            self.tell(LinkEvent::Answer { id, reply: b(request) });
        }
    }

    fn correct(&mut self, id: u64, tab: u64, ask: &CorrectAsk) {
        let brain = self.with(|l| {
            l.corrections.push((id, tab, ask.clone()));
            l.open_corrections.push(id);
            l.correct_brain.clone()
        });
        if let Some(b) = brain {
            self.corrected(id, b(ask));
        }
    }

    fn cancel(&mut self, id: u64) {
        let (open, correction) = self.with(|l| {
            l.cancels.push(id);
            (l.open.iter().any(|(i, _)| *i == id), l.open_corrections.contains(&id))
        });
        if open {
            self.answer_none(id, NoAnswer::Dropped);
        }
        if correction {
            self.corrected(id, CorrectReply::None(NoCorrection::Busy));
        }
    }

    fn warm(&mut self) {
        self.with(|l| l.warms += 1);
    }

    fn count(&mut self, counts: Counts) {
        self.with(|l| l.counts.push(counts));
    }

    fn judge(&mut self, judged: Judged) {
        self.with(|l| l.judged.push(judged));
    }

    fn keep(&mut self, word: &str) {
        self.with(|l| l.kept.push(word.to_string()));
    }

    fn provide(&mut self, on: bool, typed_at: u64) {
        self.with(|l| l.provides.push((on, typed_at)));
    }

    fn texts_reply(&mut self, reply: TextsReply) {
        self.with(|l| l.texts_replies.push(reply));
    }

    fn stop(&mut self) {
        self.with(|l| l.stopped = true);
    }
}

// ---- the rig ----

/// A loop, a fake system, a fake link and a manual clock, in one place; the data folder is a folder of the test's own.
pub struct Rig {
    pub looper: Looper,
    pub sys: FakeSystem,
    pub link: FakeLink,
    pub clock: Arc<ManualClock>,
    pub bag: SharedBag,
    pub dir: std::path::PathBuf,
    events: Receiver<Event>,
    links: Receiver<LinkEvent>,
}

impl Rig {
    /// A rig with its data in `dir` (nothing outside it is touched: the bag's key is in memory).
    pub fn new(dir: &std::path::Path) -> Rig {
        let clock = Arc::new(ManualClock::new());
        let sys = FakeSystem::new();
        sys.use_clock(clock.clone());
        let link = FakeLink::new();
        let bag = Bag::new(dir.join("bag"), Box::new(MemoryKeyStore::new()), clock.clone()).shared();
        let settings = SettingsFile::open(dir.join("desktop.json"));
        let mut looper = Looper::new(Config {
            system: Box::new(sys.clone()),
            link: Box::new(link.clone()),
            clock: clock.clone(),
            settings,
            bag: bag.clone(),
            speech: plain_speech(),
        });
        let (etx, events) = mpsc::channel();
        let (ltx, links) = mpsc::channel();
        let ltx = Mutex::new(ltx);
        looper.begin(etx, Arc::new(move |e| drop(ltx.lock().unwrap().send(e)))).expect("the fake starts");
        let mut rig = Rig { looper, sys, link, clock, bag, dir: dir.to_path_buf(), events, links };
        rig.pump();
        rig
    }

    /// Tells the loop everything that has been sent to it (not reading yet).
    pub fn pump(&mut self) {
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

    /// Lets `ms` of time pass, doing what is due when it is due (in steps of at least 1 ms), telling the loop what comes.
    pub fn advance(&mut self, ms: u64) {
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
        }
        self.pump();
        self.looper.poll();
        self.pump();
    }

    /// Types `text` a character at a time, `gap` ms apart (a person's pace is 100–200).
    pub fn type_str(&mut self, text: &str, gap: u64) {
        for c in text.chars() {
            self.sys.type_char(c);
            self.advance(gap);
        }
    }

    /// Types `text` while the host has nothing to say to any request, then lets it wait for the test: the last request stays out.
    pub fn type_then_ask(&mut self, text: &str, gap: u64) {
        let mut chars: Vec<char> = text.chars().collect();
        let last = chars.pop();
        self.link.quiet();
        for c in chars {
            self.sys.type_char(c);
            self.advance(gap);
        }
        self.link.clear_brain();
        if let Some(c) = last {
            self.sys.type_char(c);
            self.advance(gap);
        }
    }

    /// Presses a key and lets the loop deal with it.
    pub fn press(&mut self, k: Key) {
        self.sys.press(k);
        self.advance(1);
    }

    /// The host answers the last request with a word.
    pub fn answer_last(&mut self, word: &str, next: &str) {
        let (id, ..) = self.link.last_ask().expect("a request was sent");
        self.link.answer(id, answer(word, next));
        self.pump();
    }

    /// The wall clock now (ms since 1970).
    pub fn clock_wall(&self) -> u64 {
        self.clock.wall()
    }

    /// Writes a settings change the way the settings window does, and tells the loop.
    pub fn change_settings(&mut self, patch: serde_json::Value) {
        let mut f = SettingsFile::open(self.dir.join("desktop.json"));
        f.update(&patch).expect("a valid change");
        self.looper.handle(Input::Control(crate::run::Control::SettingsChanged));
    }
}

/// An answer that shows `word` (and `next`).
pub fn answer(word: &str, next: &str) -> Answer {
    Answer {
        word: word.into(),
        next: next.into(),
        conf: 0.9,
        conf_next: if next.is_empty() { 0.0 } else { 0.8 },
        show: true,
        show_next: !next.is_empty(),
        plan: Some(grayling_typing::types::Plan::Mix),
        ..Answer::default()
    }
}
